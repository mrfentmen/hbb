//! Gateway turn-prepare decisions (`gateway/run_turn_prepare.py` @ a6d60ed).
//!
//! PARITY: upstream helpers for session route resolution, model recovery,
//! channel overrides, per-turn agent config, session-open flags, and turn
//! owner identity. Upstream tests: `tests/gateway/test_turn_request_overrides.py`,
//! `test_fast_command.py`, `test_pre_agent_primary_auth_failure.py`,
//! `test_session_policy.py`, and the run-prepare helper cases in
//! `test_session_mutation_model.py` / `test_bare_custom_route_identity.py`.
//!
//! The async `GatewayTurnPrepareMixin` orchestrates the runner, async session
//! store, hooks, adapters, and leases owned by other lanes. This module owns
//! its observable decisions; provider/config lookups are injected seams rather
//! than stubs. No async loop or delivery is started here.

use serde_json::{json, Map, Value};

/// `RuntimeMap` used by the gateway's runtime kwargs.
pub type RuntimeMap = Map<String, Value>;

/// `agent.fast_mode.STATIC_TIERS`.
pub const STATIC_TIERS: [&str; 2] = ["priority", "ultrafast"];

const SNAPSHOT_KEYS: [&str; 9] = [
    "provider",
    "requested_provider",
    "api_key",
    "base_url",
    "api_mode",
    "max_tokens",
    "credential_pool",
    "request_overrides",
    "capabilities",
];

/// The channel-override fields the resolver reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelOverride {
    pub model: Option<String>,
    pub provider: Option<String>,
}

/// Last-known-good models used by `_recover_or_remember_model`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryState {
    pub session_last: Option<String>,
    pub star_last: Option<String>,
}

/// What the caller must persist after model resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryResult {
    pub model: Option<String>,
    pub remember_session: bool,
    pub remember_star: bool,
}

/// `_hmwa_open_session` flag consumption.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionOpenFlags {
    pub was_auto_reset: bool,
    pub is_fresh_reset: bool,
    pub is_new_session: bool,
}

// Upstream uses Python truthiness on already-normalized strings here: a
// whitespace-only string is still truthy and must not be recovered over.
fn non_empty(value: Option<&str>) -> bool {
    value.is_some_and(|text| !text.is_empty())
}

fn as_text(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str)
}

fn trim_slash(value: &str) -> &str {
    value.trim_end_matches('/')
}

/// `_default_model_if_unset`: use the provider's catalog default only when no
/// model is configured. `fallback` is the already-guarded resolver answer.
pub fn default_model_if_unset(
    model: Option<&str>,
    runtime: &RuntimeMap,
    fallback: Option<&str>,
) -> Option<String> {
    let provider = as_text(runtime.get("provider"));
    if non_empty(model) || provider.is_none() {
        return model.map(str::to_owned);
    }
    fallback.map(str::to_owned)
}

/// `_session_override_snapshot`: only runtime keys, with a copied capabilities
/// map (private metadata must never reach an agent kwargs spread).
pub fn session_override_snapshot(over: &RuntimeMap) -> RuntimeMap {
    let mut snapshot = RuntimeMap::new();
    for key in SNAPSHOT_KEYS {
        snapshot.insert(
            key.to_owned(),
            over.get(key).cloned().unwrap_or(Value::Null),
        );
    }
    let capabilities = match over.get("capabilities") {
        Some(Value::Object(map)) => map.clone(),
        _ => RuntimeMap::new(),
    };
    snapshot.insert("capabilities".to_owned(), Value::Object(capabilities));
    snapshot
}

/// `_session_override_uses_managed_oauth`: only an official Codex/xAI route on
/// the provider's default or documented override host borrows the OAuth
/// credential. `managed_hosts` comes from the caller's provider registry and
/// secret scope.
pub fn session_override_uses_managed_oauth(
    over: Option<&RuntimeMap>,
    managed_hosts: &[&str],
) -> bool {
    let Some(over) = over else {
        return false;
    };
    if over
        .get("owns_credentials")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return false;
    }
    let provider = as_text(over.get("provider")).unwrap_or("");
    if provider != "openai-codex" && provider != "xai-oauth" {
        return false;
    }
    let Some(base_url) = as_text(over.get("base_url")) else {
        return false;
    };
    let base_url = trim_slash(base_url);
    managed_hosts
        .iter()
        .any(|host| !host.is_empty() && trim_slash(host) == base_url)
}

/// `_resolve_session_override_runtime`: validate a managed-OAuth refresh and
/// write the resolved credential back onto the session override. A non-managed
/// route's resolution is returned without mutating the snapshot.
pub fn resolve_session_override_runtime(
    over: &mut RuntimeMap,
    managed_oauth: bool,
    runtime: RuntimeMap,
) -> Result<RuntimeMap, String> {
    if managed_oauth {
        let provider_matches = as_text(runtime.get("provider")) == as_text(over.get("provider"))
            && as_text(over.get("provider")).is_some();
        let base_matches = match (
            as_text(runtime.get("base_url")),
            as_text(over.get("base_url")),
        ) {
            (Some(runtime_base), Some(over_base)) => {
                trim_slash(runtime_base) == trim_slash(over_base)
            }
            _ => false,
        };
        let has_key = non_empty(as_text(runtime.get("api_key")));
        if !provider_matches || !base_matches || !has_key {
            return Err("Managed OAuth resolution no longer matches the session route".to_owned());
        }
        let api_key = runtime.get("api_key").cloned().unwrap_or(Value::Null);
        let pool = runtime
            .get("credential_pool")
            .cloned()
            .unwrap_or(Value::Null);
        over.insert("api_key".to_owned(), api_key);
        over.insert("credential_pool".to_owned(), pool);
    }
    Ok(runtime)
}

/// `_resolve_channel_runtime`: a channel's model wins; its provider is resolved
/// for that model, and the provider's bundled model is adopted only when the
/// channel named none.
pub fn resolve_channel_runtime<F>(
    channel: Option<&ChannelOverride>,
    model: Option<String>,
    runtime: RuntimeMap,
    resolver: F,
) -> (Option<String>, RuntimeMap)
where
    F: Fn(&str, Option<&str>) -> (RuntimeMap, Option<String>),
{
    let Some(channel) = channel else {
        return (model, runtime);
    };
    let mut model = model;
    let mut runtime = runtime;
    if let Some(channel_model) = &channel.model {
        model = Some(channel_model.clone());
    }
    if let Some(provider) = &channel.provider {
        let (resolved, bundled_model) = resolver(provider, model.as_deref());
        runtime = resolved;
        runtime.remove("model");
        if bundled_model.is_some() && channel.model.is_none() {
            model = bundled_model;
        }
    }
    (model, runtime)
}

/// `gateway.run._deep_merge_request_overrides`: nested dictionaries merge,
/// override values win, and neither input is aliased.
pub fn deep_merge_request_overrides(
    base: Option<&RuntimeMap>,
    over: Option<&RuntimeMap>,
) -> RuntimeMap {
    let mut merged = base.cloned().unwrap_or_default();
    if let Some(over) = over {
        for (key, value) in over {
            match (merged.get(key), value) {
                (Some(Value::Object(base_map)), Value::Object(over_map)) => {
                    let nested = deep_merge_request_overrides(Some(base_map), Some(over_map));
                    merged.insert(key.clone(), Value::Object(nested));
                }
                _ => {
                    merged.insert(key.clone(), value.clone());
                }
            }
        }
    }
    merged
}

/// `_resolve_turn_agent_config`: the route snapshot carried with one turn.
/// `fast` mirrors `resolve_fast_mode_overrides(model, provider, base_url, tier)`.
pub fn resolve_turn_agent_config<F>(
    model: &str,
    runtime_kwargs: &RuntimeMap,
    service_tier: Option<&str>,
    fast: F,
) -> Value
where
    F: Fn(&str, Option<&str>, Option<&str>, Option<&str>) -> Option<RuntimeMap>,
{
    let keys = [
        "api_key",
        "base_url",
        "provider",
        "requested_provider",
        "api_mode",
        "command",
        "args",
        "credential_pool",
        "max_tokens",
        "capabilities",
    ];
    let mut runtime = RuntimeMap::new();
    for key in keys {
        runtime.insert(
            key.to_owned(),
            runtime_kwargs.get(key).cloned().unwrap_or(Value::Null),
        );
    }
    let args = runtime_kwargs
        .get("args")
        .cloned()
        .unwrap_or_else(|| json!([]));
    runtime.insert("args".to_owned(), args);
    let capabilities = match runtime_kwargs.get("capabilities") {
        Some(Value::Object(map)) => map.clone(),
        _ => RuntimeMap::new(),
    };
    runtime.insert("capabilities".to_owned(), Value::Object(capabilities));

    let signature = json!([
        model,
        runtime["provider"],
        runtime["requested_provider"],
        runtime["base_url"],
        runtime["api_mode"],
        runtime["command"],
        runtime["args"],
    ]);
    let base_overrides = runtime_kwargs
        .get("request_overrides")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let request_overrides = if service_tier.is_some_and(|tier| STATIC_TIERS.contains(&tier)) {
        let fast_overrides = fast(
            model,
            as_text(runtime.get("provider")),
            as_text(runtime.get("base_url")),
            service_tier,
        );
        deep_merge_request_overrides(Some(&base_overrides), fast_overrides.as_ref())
    } else {
        base_overrides
    };
    json!({
        "model": model,
        "runtime": runtime,
        "signature": signature,
        "service_tier": service_tier,
        "request_overrides": request_overrides,
    })
}

/// `_recover_or_remember_model`: an empty resolution is a transient config-cache
/// miss, so reuse the last-known-good model; otherwise cache the good one.
pub fn recover_model(
    model: Option<String>,
    state: &RecoveryState,
    has_session: bool,
) -> RecoveryResult {
    if !non_empty(model.as_deref()) {
        return RecoveryResult {
            model: state
                .session_last
                .clone()
                .or_else(|| state.star_last.clone()),
            ..Default::default()
        };
    }
    RecoveryResult {
        model,
        remember_session: has_session,
        remember_star: true,
    }
}

/// `_hmwa_open_session` flags: both reset markers are consumed by the caller,
/// and a fresh session is `created_at == updated_at` or either reset.
pub fn session_open_flags(
    was_auto_reset: bool,
    is_fresh_reset: bool,
    created_at: &str,
    updated_at: &str,
) -> SessionOpenFlags {
    SessionOpenFlags {
        was_auto_reset,
        is_fresh_reset,
        is_new_session: created_at == updated_at || was_auto_reset || is_fresh_reset,
    }
}

/// The per-turn owner stamp from `_hmwa_prepare_turn`: UUID5 over the JSON
/// transport namespace for a keyed message, UUID4 for a keyless turn.
pub fn turn_owner(
    platform: &str,
    profile: Option<&str>,
    scope_id: Option<&str>,
    chat_id: &str,
    thread_id: Option<&str>,
    message_id: Option<&str>,
) -> String {
    let Some(message_id) = message_id.filter(|id| !id.is_empty()) else {
        return uuid_v4();
    };
    let parts = [
        Some(platform),
        profile,
        scope_id,
        Some(chat_id),
        thread_id,
        Some(message_id),
    ];
    let rendered: Vec<String> = parts
        .iter()
        .map(|part| match part {
            Some(text) => serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned()),
            None => "null".to_owned(),
        })
        .collect();
    let name = format!("[{}]", rendered.join(", "));

    // uuid.NAMESPACE_URL bytes (RFC 4122).
    const NAMESPACE_URL: [u8; 16] = [
        0x6b, 0xa7, 0xb8, 0x11, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30,
        0xc8,
    ];
    let mut input = NAMESPACE_URL.to_vec();
    input.extend_from_slice(name.as_bytes());
    let digest = sha1(&input);
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format_uuid(&bytes)
}

fn uuid_v4() -> String {
    let mut bytes: [u8; 16] = rand::random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format_uuid(&bytes)
}

fn format_uuid(bytes: &[u8; 16]) -> String {
    let hex = |part: &[u8]| {
        let mut out = String::with_capacity(part.len() * 2);
        for byte in part {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    };
    format!(
        "{}-{}-{}-{}-{}",
        hex(&bytes[0..4]),
        hex(&bytes[4..6]),
        hex(&bytes[6..8]),
        hex(&bytes[8..10]),
        hex(&bytes[10..16])
    )
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h = [
        0x67452301u32,
        0xefcdab89,
        0x98badcfe,
        0x10325476,
        0xc3d2e1f0,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in w.iter_mut().enumerate().take(16) {
            let offset = 4 * i;
            *word = u32::from_be_bytes([
                block[offset],
                block[offset + 1],
                block[offset + 2],
                block[offset + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut digest = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        digest[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}
