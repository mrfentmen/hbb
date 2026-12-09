//! Agent-cache decisions from `gateway/run_agent_cache.py` @ a6d60ed. Upstream
//! behavior tests: `tests/gateway/test_agent_cache.py`,
//! `test_skip_context_files_wiring.py`, `test_agent_cache_pressure.py`.
//!
//! The 1,174-line upstream module is a `GatewayRunner` mixin that owns live
//! agents, profile-scoped release threads and the session store. This port
//! carries its deterministic core: config signatures, cache-busting config
//! extraction, session model overrides, run generations, one-shot restore and
//! sidecar notes, plus the LRU/idle/pressure eviction plans. Live teardown,
//! locking and profile scope stay in the gateway runtime and are injected.
//!
//! Divergences (RULES §2, documented because these contracts are not ported):
//! - The 16-hex signature is FNV-1a over canonical fields, not SHA-256. The
//!   pinned contract is stability and separation (full credentials, key order),
//!   not a particular digest; no new dependency is added.
//! - Config defaults, registry generation, memory identity, credential-pool
//!   resolution, the clock and `now` are passed in by the caller.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value};

/// Config keys that must rebuild a cached agent (`gateway/run.py:3882-3898`).
pub const CACHE_BUSTING_CONFIG_KEYS: [(&str, &str); 28] = [
    ("model", "context_length"),
    ("compression", "enabled"),
    ("compression", "progress_notices"),
    ("compression", "threshold"),
    ("compression", "model_thresholds"),
    ("compression", "threshold_tokens"),
    ("compression", "codex_gpt55_autoraise"),
    ("compression", "codex_app_server_auto"),
    ("compression", "codex_responses_native"),
    ("compression", "codex_responses_compact_threshold"),
    ("compression", "in_place"),
    ("compression", "checkpoint_required"),
    ("compression", "micro_compact"),
    ("compression", "micro_compact_every_n_turns"),
    ("compression", "micro_compact_defrag_threshold_tokens"),
    ("compression", "target_ratio"),
    ("compression", "tail_mode"),
    ("compression", "protect_last_n"),
    ("compression", "proactive_prune_tokens"),
    ("compression", "proactive_prune_min_result_chars"),
    ("compression", "proactive_prune_min_reclaim_tokens"),
    ("compression", "min_tail_user_messages"),
    ("agent", "disabled_toolsets"),
    ("memory", "provider"),
    ("checkpoints", "enabled"),
    ("checkpoints", "max_snapshots"),
    ("checkpoints", "max_total_size_mb"),
    ("checkpoints", "max_file_size_mb"),
];

/// Partial override fields layered onto runtime kwargs (`run_agent_cache.py:32-34`).
pub const OVERRIDE_APPLY_KEYS: [&str; 8] = [
    "provider",
    "requested_provider",
    "api_key",
    "base_url",
    "api_mode",
    "credential_pool",
    "capabilities",
    "max_tokens",
];

/// A cache entry is a bare agent or an `(agent, signature, ...)` tuple (`:37-44`).
#[derive(Debug, Clone, PartialEq)]
pub enum CacheEntry {
    Bare(String),
    Tuple(Vec<Value>),
}

impl CacheEntry {
    /// `_first_agent`: unwrap either shape.
    pub fn first_agent(&self) -> Option<&str> {
        match self {
            Self::Bare(agent) => Some(agent),
            Self::Tuple(values) if !values.is_empty() => values[0].as_str(),
            Self::Tuple(_) => None,
        }
    }

    /// `_tuple_agent`: only tuple-shaped entries yield an agent.
    pub fn tuple_agent(&self) -> Option<&str> {
        match self {
            Self::Tuple(values) if !values.is_empty() => values[0].as_str(),
            _ => None,
        }
    }
}

fn fnv16(input: &str) -> String {
    let mut hash = 0xcbf29ce4_8422_325u64;
    for byte in input.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn canonical_map(values: &BTreeMap<String, String>) -> String {
    values
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// The fields of `_agent_config_signature` (`:102-142`). `api_key` is
/// fingerprinted in full: shared JWT prefixes must not collide.
pub struct SignatureInput<'a> {
    pub model: &'a str,
    pub api_key: &'a str,
    pub base_url: &'a str,
    pub provider: &'a str,
    pub requested_provider: &'a str,
    pub api_mode: &'a str,
    pub capabilities: BTreeMap<String, String>,
    pub enabled_toolsets: Vec<String>,
    pub ephemeral_prompt: &'a str,
    pub cache_keys: BTreeMap<String, String>,
    pub user_id: &'a str,
    pub user_id_alt: &'a str,
    pub skip_context_files: bool,
}

impl Default for SignatureInput<'_> {
    fn default() -> Self {
        Self {
            model: "",
            api_key: "",
            base_url: "",
            provider: "",
            requested_provider: "",
            api_mode: "",
            capabilities: BTreeMap::new(),
            enabled_toolsets: Vec::new(),
            ephemeral_prompt: "",
            cache_keys: BTreeMap::new(),
            user_id: "",
            user_id_alt: "",
            skip_context_files: false,
        }
    }
}

/// `_agent_config_signature`: a stable 16-hex key derived from agent config.
pub fn agent_config_signature(input: SignatureInput<'_>) -> String {
    let mut toolsets = input.enabled_toolsets;
    toolsets.sort();
    let fields = [
        input.model.to_owned(),
        fnv16(input.api_key),
        input.base_url.to_owned(),
        input.provider.to_owned(),
        input.requested_provider.to_owned(),
        input.api_mode.to_owned(),
        canonical_map(&input.capabilities),
        toolsets.join(","),
        input.ephemeral_prompt.to_owned(),
        canonical_map(&input.cache_keys),
        input.user_id.to_owned(),
        input.user_id_alt.to_owned(),
        input.skip_context_files.to_string(),
    ];
    fnv16(&fields.join("\u{1f}"))
}

fn cfg_get<'a>(config: Option<&'a Map<String, Value>>, section: &str, key: &str) -> Option<&'a Value> {
    config?
        .get(section)?
        .as_object()?
        .get(key)
}

fn cfg_value<'a>(
    config: Option<&'a Map<String, Value>>,
    defaults: &'a Map<String, Value>,
    section: &str,
    key: &str,
) -> Value {
    cfg_get(config, section, key)
        .or_else(|| cfg_get(Some(defaults), section, key))
        .cloned()
        .unwrap_or(Value::Null)
}

/// `_extract_cache_busting_config` (`:51-74`): absent values take the shipped
/// default; explicit null stays null; `checkpoints: true` is the legacy toggle.
pub fn extract_cache_busting_config(
    user_config: Option<&Map<String, Value>>,
    defaults: &Map<String, Value>,
    registry_generation: Option<&Value>,
    memory_identity: &BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for (section, key) in CACHE_BUSTING_CONFIG_KEYS {
        let legacy_bool = section == "checkpoints"
            && user_config
                .and_then(|config| config.get(section))
                .and_then(Value::as_bool)
                .is_some();
        let value = if legacy_bool {
            let toggle = user_config
                .and_then(|config| config.get(section))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if key == "enabled" {
                Value::Bool(toggle)
            } else {
                cfg_value(None, defaults, section, key)
            }
        } else {
            cfg_value(user_config, defaults, section, key)
        };
        out.insert(format!("{section}.{key}"), value);
    }
    out.insert(
        "tools.registry_generation".to_owned(),
        registry_generation.cloned().unwrap_or(Value::Null),
    );
    for (key, value) in memory_identity {
        out.insert(format!("memory.{key}"), value.clone());
    }
    out
}

/// `_snapshot_session_model_override` (`:225-228`).
#[derive(Debug, Clone, PartialEq)]
pub struct OverrideSnapshot {
    pub had_override: bool,
    pub override_value: Option<Map<String, Value>>,
}

pub fn snapshot_override(current: Option<&Map<String, Value>>) -> OverrideSnapshot {
    OverrideSnapshot {
        had_override: current.is_some(),
        override_value: current.cloned(),
    }
}

/// `_restore_session_model_override` (`:240-248`): a one-shot switch restores
/// the standing override, or clears it when none was recorded.
pub fn restored_override(snapshot: &OverrideSnapshot) -> Option<Map<String, Value>> {
    if snapshot.had_override {
        snapshot.override_value.clone()
    } else {
        None
    }
}

/// `_apply_session_model_override` (`:199-223`): partial overrides never
/// clobber defaults; `request_overrides` is applied even when explicitly null.
pub fn apply_session_model_override(
    model: &str,
    runtime: &mut Map<String, Value>,
    override_value: Option<&Map<String, Value>>,
    credential_pool: impl Fn(&str) -> Option<String>,
) -> String {
    let Some(override_value) = override_value else {
        return model.to_owned();
    };
    let new_model = override_value
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(model)
        .to_owned();
    for key in OVERRIDE_APPLY_KEYS {
        if let Some(value) = override_value.get(key) {
            if !matches!(value, Value::Null) {
                runtime.insert(key.to_owned(), value.clone());
            }
        }
    }
    if let Some(value) = override_value.get("request_overrides") {
        runtime.insert("request_overrides".to_owned(), value.clone());
    }
    let provider = override_value.get("provider").and_then(Value::as_str);
    let has_key = runtime
        .get("api_key")
        .is_some_and(|value| !matches!(value, Value::Null));
    let pool_missing = runtime
        .get("credential_pool")
        .is_none_or(|value| matches!(value, Value::Null));
    if has_key && pool_missing {
        if let Some(pool) = provider.and_then(credential_pool) {
            runtime.insert("credential_pool".to_owned(), Value::String(pool));
        }
    }
    new_model
}

/// Monotonic per-session run generations (`_begin_...` / `_invalidate_...`).
#[derive(Debug, Default)]
pub struct RunGenerations {
    values: BTreeMap<String, u64>,
}

impl RunGenerations {
    /// `_begin_session_run_generation`: increments and never resets.
    pub fn begin(&mut self, session_key: &str) -> u64 {
        if session_key.is_empty() {
            return 0;
        }
        let entry = self.values.entry(session_key.to_owned()).or_insert(0);
        *entry += 1;
        *entry
    }

    /// `_invalidate_session_run_generation`: a fresh token after /stop or /new.
    pub fn invalidate(&mut self, session_key: &str) -> u64 {
        self.begin(session_key)
    }

    pub fn current(&self, session_key: &str) -> u64 {
        self.values.get(session_key).copied().unwrap_or(0)
    }

    /// `_is_session_run_current`: an empty key is always current.
    pub fn is_current(&self, session_key: &str, generation: u64) -> bool {
        session_key.is_empty() || self.current(session_key) == generation
    }
}

/// Per-turn must-deliver notes (`_set_pending_turn_sidecar_notes` etc.).
#[derive(Debug, Default)]
pub struct SidecarNotes {
    values: BTreeMap<String, Vec<String>>,
}

impl SidecarNotes {
    pub fn set(&mut self, session_key: &str, notes: Vec<String>) {
        if session_key.is_empty() || notes.is_empty() {
            return;
        }
        self.values.insert(session_key.to_owned(), notes);
    }

    /// One-shot: staged notes are returned and cleared.
    pub fn consume(&mut self, session_key: &str) -> Vec<String> {
        self.values.remove(session_key).unwrap_or_default()
    }
}

/// `_enforce_agent_cache_cap`: only the oldest `len - cap` positions are
/// candidates; a mid-turn entry is skipped rather than evicting a newer one.
pub fn plan_cap_evictions(
    ordered: &[(String, Option<String>)],
    cap: usize,
    running: &HashSet<String>,
) -> Vec<String> {
    let candidates = ordered.len().saturating_sub(cap);
    ordered
        .iter()
        .take(candidates)
        .filter(|(_, agent)| agent.as_ref().is_none_or(|agent| !running.contains(agent)))
        .map(|(key, _)| key.clone())
        .collect()
}

/// `_sweep_idle_cached_agents`: idle past TTL, skipping mid-turn agents.
pub fn plan_idle_evictions(
    entries: &[(String, Option<f64>)],
    now: f64,
    idle_ttl: f64,
    running: &HashSet<String>,
) -> Vec<String> {
    entries
        .iter()
        .filter(|(key, last_activity)| {
            if running.contains(key) {
                return false;
            }
            last_activity.is_some_and(|last| now - last > idle_ttl)
        })
        .map(|(key, _)| key.clone())
        .collect()
}

/// `_sweep_agent_cache_under_pressure`: protect the newest sessions, then
/// shed evictable LRU agents up to the per-pass cap.
pub fn plan_pressure_evictions(
    ordered: &[(String, String)],
    evictable: impl Fn(&str, &str) -> bool,
    max_evictions: usize,
    protect_recent: usize,
) -> Vec<String> {
    ordered
        .iter()
        .enumerate()
        .skip(protect_recent)
        .filter(|(_, (key, agent))| evictable(key, agent))
        .take(max_evictions)
        .map(|(_, (key, _))| key.clone())
        .collect()
}
