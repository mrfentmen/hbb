//! One-shot keyless-ring rescue for failed keyed/configured web calls.
//!
//! PARITY: `tools/web_tools_rescue.py` @ a6d60ed (159 lines, whole module).
//! Stateless by design: a rescue routes THIS call through the free-tier ring;
//! the next search/extract call attempts the chosen backend again. Callers must
//! never cache a rescue-served response. Logs under the origin
//! (`tools.web_tools`) logger — here `log::warn!`/`log::debug!`.
//!
//! PORT SEAMS (every upward import the Python module performs; the caller
//! supplies the already-read verdict, so this crate stays below agent/cli):
//! - `tools.web_tools._load_web_config` → caller passes
//!   `config_keyless_rescue: Option<bool>` (`None` = unset = default on).
//! - `agent.web_search_registry._keyless_tier_enabled` → caller passes
//!   `keyless_tier_enabled: Option<bool>` (`None` = read failed = fail-closed,
//!   mirroring the upstream `except Exception: return False`).
//! - `plugins.web.firecrawl.provider._use_keyless_ring` (firecrawl) and
//!   `agent.web_search_provider.get_provider_env` +
//!   `plugins.web.keyless_mcp.use_keyless` (other ring vendors) → caller passes
//!   the already-computed `vendor_walked_ring: Option<bool>` (`None` = probe
//!   failed = not eligible, mirroring the upstream `except` in
//!   `_rescue_eligible`). The `auto` branch of `use_keyless` is
//!   [`use_keyless_auto`]; the `free`/`paid` `provider_tier` override lives in
//!   config and is read by the caller.
//! - `agent.web_search_provider.get_provider_env("PERPLEXITY_API_KEY")`,
//!   `tools.web_tools._managed_web_search`,
//!   `tools.web_tools._is_tool_gateway_ready`, and
//!   `agent.web_search_registry.get_provider("firecrawl").search` → caller
//!   checks [`should_attempt_managed_fallback`], performs the ring call, then
//!   folds it with [`apply_managed_fallback`].
//! - `plugins.web.keyless_mcp.search_with_failover` / `extract_with_failover`
//!   → caller performs the ring call between [`plan_extract_rescue`] and
//!   [`apply_extract_rescue`] (search: between the backend failure and
//!   [`apply_search_rescue`]).
//!
//! Message shapes mirror the upstream dicts via `serde_json::Value`:
//! search `{"success": bool, "error"?: str, "data"?: object}`; extract entries
//! are objects with `url/title/content/error/metadata/blocked_by_policy`.
//! Truncation uses Unicode scalar (`char`) counts like Python slicing.

use serde_json::{Map, Value};

/// Ring vendors that can ride the anonymous keyless ring.
/// Upstream `plugins.web.keyless_mcp._KEYLESS_RING` @ a6d60ed.
pub const KEYLESS_RING: [&str; 4] = ["exa", "parallel", "firecrawl", "keenable"];

/// Upstream `_RING_KEY_VARS`: ring vendor → env var holding its paid key.
/// Keyed mode (var set) ⇒ eligible for rescue.
pub fn ring_key_var(name: &str) -> Option<&'static str> {
    match name {
        "exa" => Some("EXA_API_KEY"),
        "parallel" => Some("PARALLEL_API_KEY"),
        "firecrawl" => Some("FIRECRAWL_API_KEY"),
        "keenable" => Some("KEENABLE_API_KEY"),
        _ => None,
    }
}

/// True when `name` is a keyless-ring vendor.
pub fn is_ring_vendor(name: &str) -> bool {
    KEYLESS_RING.contains(&name)
}

/// Upstream `_keyless_rescue_enabled`: `web.keyless_rescue` (default on),
/// implicitly off when the keyless tier is disabled.
///
/// `config_keyless_rescue`: `None` = unset = default on.
/// `keyless_tier_enabled`: `None` = tier read failed = off (fail-closed).
pub fn keyless_rescue_enabled(
    config_keyless_rescue: Option<bool>,
    keyless_tier_enabled: Option<bool>,
) -> bool {
    if !config_keyless_rescue.unwrap_or(true) {
        return false;
    }
    matches!(keyless_tier_enabled, Some(true))
}

/// Python `bool(value)` for the JSON shapes this module inspects.
/// Missing/`Null`/`false`/`""`/empty array/object/zero number ⇒ false.
fn value_is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

/// Upstream `use_keyless` auto branch: keyless only when no key and the tier
/// is enabled. The `free`/`paid` `provider_tier` override is read by the
/// caller from `web.provider_tier.<name>`.
pub fn use_keyless_auto(api_key: &str, tier_enabled: bool) -> bool {
    api_key.is_empty() && tier_enabled
}

/// Upstream `_rescue_eligible`: any call that did NOT go through the keyless
/// ring is eligible — a non-ring backend, a ring vendor in keyed mode, or a
/// ring vendor routed through the managed gateway / self-hosted instance. A
/// ring vendor that walked the ring is NOT eligible.
///
/// `provider_name`: `None` = no provider = not eligible.
/// `vendor_walked_ring`: only read for ring vendors; `Some(true)` = walked the
/// ring (not eligible), `Some(false)` = keyed/managed/self-hosted (eligible),
/// `None` = eligibility probe failed = not eligible (fail-closed).
pub fn rescue_eligible(
    provider_name: Option<&str>,
    rescue_enabled: bool,
    vendor_walked_ring: Option<bool>,
) -> bool {
    if !rescue_enabled {
        return false;
    }
    let name = match provider_name {
        None => return false,
        Some(n) => n,
    };
    if !is_ring_vendor(name) {
        return true;
    }
    match vendor_walked_ring {
        Some(walked) => {
            if walked {
                log::debug!("rescue ineligible for keyless-mode '{name}' (already walked ring)");
            }
            !walked
        }
        None => {
            log::debug!("rescue eligibility check failed for '{name}'; failing closed");
            false
        }
    }
}

/// First `max` Unicode scalars of `s` (Python `s[:max]` semantics).
fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

/// Upstream `_managed_search_fallback` gate: only a `perplexity` provider with
/// no `PERPLEXITY_API_KEY`, while on the managed route with a ready gateway,
/// attempts managed Firecrawl for this call. A caller on free fast search
/// alone never reaches it.
pub fn should_attempt_managed_fallback(
    provider_name: &str,
    perplexity_key: &str,
    managed_search: bool,
    gateway_ready: bool,
) -> bool {
    provider_name == "perplexity"
        && perplexity_key.is_empty()
        && managed_search
        && gateway_ready
}

/// Upstream managed-fallback annotation for the billed path.
fn managed_backend_error(original_error: &str) -> String {
    let head = if original_error.is_empty() {
        "unknown error".to_string()
    } else {
        truncate_chars(original_error, 300)
    };
    format!(
        "Primary managed search failed this call ({head}); result served by the managed fallback. The next call will use the primary again."
    )
}

/// Upstream `_managed_search_fallback` fold: `Some` annotated response when the
/// managed Firecrawl call succeeded; `None` leaves the original error for
/// keyless rescue (fallback failure is logged by the caller path).
pub fn apply_managed_fallback(original_error: &str, fallback: Value) -> Option<Value> {
    if !fallback
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        if let Some(err) = fallback.get("error").and_then(Value::as_str) {
            log::warn!(
                "managed Firecrawl fallback failed too: {}",
                truncate_chars(err, 200)
            );
        } else {
            log::warn!("managed Firecrawl fallback failed too");
        }
        return None;
    }
    let mut out = fallback;
    let entry = out
        .as_object_mut()
        .map(|_| ())
        .map(|()| out.get_mut("data"));
    match entry {
        Some(Some(data)) if data.is_object() => {
            let map = data.as_object_mut().expect("checked object");
            map.insert(
                "fallback_from".to_string(),
                Value::String("managed_primary".to_string()),
            );
            map.insert(
                "backend_error".to_string(),
                Value::String(managed_backend_error(original_error)),
            );
        }
        _ => {
            let mut map = Map::new();
            map.insert(
                "fallback_from".to_string(),
                Value::String("managed_primary".to_string()),
            );
            map.insert(
                "backend_error".to_string(),
                Value::String(managed_backend_error(original_error)),
            );
            if let Some(obj) = out.as_object_mut() {
                obj.insert("data".to_string(), Value::Object(map));
            }
        }
    }
    Some(out)
}

/// Upstream `_rescue_search` success annotation.
fn search_backend_error(provider_name: &str, original_error: &str) -> String {
    let head = if original_error.is_empty() {
        "unknown error".to_string()
    } else {
        truncate_chars(original_error, 300)
    };
    format!(
        "Configured backend '{provider_name}' failed this call ({head}); result served by the keyless free tier. The next call will use '{provider_name}' again."
    )
}

/// Upstream `_rescue_search` fold over an already-fetched ring response.
///
/// Success ⇒ the ring response annotated with `rescued_from` + `backend_error`.
/// Ring failure ⇒ `{"success": false, "error": "<original> (keyless rescue
/// also failed: <ring error>)"}` so the original error names the user's setup.
pub fn apply_search_rescue(
    provider_name: &str,
    original_error: &str,
    rescued: Value,
) -> Value {
    log::warn!(
        "web_search backend '{provider_name}' failed ({}); one-shot keyless rescue",
        truncate_chars(original_error, 200)
    );
    if rescued
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let mut out = rescued;
        let annotated = if let Some(obj) = out.as_object_mut() {
            let map = obj
                .entry("data".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if !map.is_object() {
                *map = Value::Object(Map::new());
            }
            let data = map.as_object_mut().expect("data is object");
            data.insert(
                "rescued_from".to_string(),
                Value::String(provider_name.to_string()),
            );
            data.insert(
                "backend_error".to_string(),
                Value::String(search_backend_error(provider_name, original_error)),
            );
            true
        } else {
            false
        };
        if annotated {
            return out;
        }
        let mut data = Map::new();
        data.insert(
            "rescued_from".to_string(),
            Value::String(provider_name.to_string()),
        );
        data.insert(
            "backend_error".to_string(),
            Value::String(search_backend_error(provider_name, original_error)),
        );
        Value::Object({
            let mut obj = Map::new();
            obj.insert("success".to_string(), Value::Bool(true));
            obj.insert("data".to_string(), Value::Object(data));
            obj
        })
    } else {
        let ring_err = rescued
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let head = if original_error.is_empty() {
            "search failed".to_string()
        } else {
            original_error.to_string()
        };
        Value::Object({
            let mut obj = Map::new();
            obj.insert("success".to_string(), Value::Bool(false));
            obj.insert(
                "error".to_string(),
                Value::String(format!("{head} (keyless rescue also failed: {ring_err})")),
            );
            obj
        })
    }
}

/// Upstream `_policy_blocked_result`: a website-policy refusal — intentional,
/// never rescued (it would fetch blocked content).
pub fn policy_blocked_result(result: &Value) -> bool {
    if value_is_truthy(result.get("blocked_by_policy")) {
        return true;
    }
    let error = result
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    error.contains("blocked by website policy")
}

/// True when an extract entry carries a real (non-empty) error.
fn entry_has_error(entry: &Value) -> bool {
    match entry.get("error") {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// Planned one-shot extract rescue: which entries to re-fetch and the error
/// line the rescue is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractRescuePlan {
    /// Indices into `results` to rescue (all non-policy-blocked on parity).
    pub rescue_indices: Vec<usize>,
    /// URLs to send to the ring (parity: per-index; else the whole batch).
    pub rescue_urls: Vec<String>,
    /// First error among the rescued entries, or `"extract failed"`.
    pub original_error: String,
    /// Whether `results.len() == urls.len()` at plan time.
    pub parity: bool,
}

fn entry_url(entry: &Value) -> Option<String> {
    entry.get("url").and_then(Value::as_str).map(str::to_string)
}

/// Upstream `_rescue_extract` planning half: `None` when every failure is an
/// intentional policy block (nothing to rescue).
pub fn plan_extract_rescue(urls: &[String], results: &[Value]) -> Option<ExtractRescuePlan> {
    let parity = results.len() == urls.len();
    let mut rescue_indices = Vec::new();
    for (i, r) in results.iter().enumerate() {
        if !parity || !policy_blocked_result(r) {
            rescue_indices.push(i);
        }
    }
    if rescue_indices.is_empty() {
        return None;
    }
    let rescue_urls = if parity {
        rescue_indices
            .iter()
            .filter_map(|&i| urls.get(i).cloned())
            .collect::<Vec<_>>()
    } else {
        urls.to_vec()
    };
    let original_error = rescue_indices
        .iter()
        .filter_map(|&i| results.get(i))
        .filter_map(|r| r.get("error"))
        .filter_map(Value::as_str)
        .find(|s| !s.is_empty())
        .unwrap_or("extract failed")
        .to_string();
    log::warn!(
        "web_extract backend failed all {} URL(s) ({}); one-shot keyless rescue",
        rescue_urls.len(),
        truncate_chars(&original_error, 200)
    );
    Some(ExtractRescuePlan {
        rescue_indices,
        rescue_urls,
        original_error,
        parity,
    })
}

/// Annotate a successfully rescued entry with its origin.
fn annotate_rescued_entry(entry: &mut Value, provider_name: &str, original_error: &str) {
    if entry_has_error(entry) {
        return;
    }
    let obj = match entry.as_object_mut() {
        Some(o) => o,
        None => return,
    };
    let meta = obj
        .entry("metadata".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let map = match meta.as_object_mut() {
        Some(m) => m,
        None => return,
    };
    map.insert(
        "rescued_from".to_string(),
        Value::String(provider_name.to_string()),
    );
    map.insert(
        "backend_error".to_string(),
        Value::String(truncate_chars(original_error, 300)),
    );
    let _ = entry_url(entry);
}

/// Upstream `_rescue_extract` fold over an already-fetched ring response.
///
/// - Ring failed everywhere (non-empty, every entry errored) ⇒ original
///   results (the original errors name the user's setup).
/// - Parity and the ring returned one entry per rescued index ⇒ splice them
///   back, preserving policy-blocked entries verbatim.
/// - Otherwise the ring's list replaces the batch wholesale.
pub fn apply_extract_rescue(
    provider_name: &str,
    original_results: Vec<Value>,
    plan: &ExtractRescuePlan,
    mut ring_results: Vec<Value>,
) -> Vec<Value> {
    if !ring_results.is_empty() && ring_results.iter().all(entry_has_error) {
        return original_results;
    }
    for entry in ring_results.iter_mut() {
        annotate_rescued_entry(entry, provider_name, &plan.original_error);
    }
    if plan.parity && ring_results.len() == plan.rescue_indices.len() {
        let mut out = original_results;
        for (slot, rescued) in plan.rescue_indices.iter().zip(ring_results.into_iter()) {
            if let Some(cell) = out.get_mut(*slot) {
                *cell = rescued;
            }
        }
        out
    } else {
        ring_results
    }
}
