//! Persistent MCP tool-schema cache for lazy server startup.
//!
//! PARITY: tools/mcp/schema_cache.py @ a6d60ed (formerly
//! tools/mcp_schema_cache.py @ 5d59366; the module moved upstream, the logic
//! was re-verified entry-for-entry against the pin and is unchanged). Stores
//! per-server tool manifests on disk so MCP tools can be
//! registered into the agent snapshot without spawning the stdio child at
//! idle dashboard startup. Entries are keyed by server name + a fingerprint
//! of the connection config. SEP-2549 `ttlMs` entries expire (`written_at`
//! anchor); TTL-less entries never expire; `cacheScope` is stored but
//! irrelevant (per-user local disk).
//!
//! Eviction (task 218): upstream has NO disk eviction — an expired entry
//! stays on disk and is only a read-time miss (`get_cached_entry`,
//! tools/mcp/schema_cache.py:59-72); the only removals are `clear_cache_entry`
//! and overwrites. The parity test pins TTL expiry, TTL-less permanence,
//! clear, fingerprint mismatch, and the TTL-rewrite `written_at` advance
//! (upstream tests/tools/mcp/test_mcp_schema_cache_ttl.py). No generation
//! seam exists in this module, so there is nothing to invalidate by
//! generation.

use std::path::PathBuf;
use std::sync::Mutex;

use hermes_utils::atomic::atomic_json_write;
use once_cell::sync::Lazy;
use serde_json::{json, Value};

const CACHE_FILENAME: &str = "mcp_schema_cache.json";

/// Cache access is serialized like upstream's `_cache_lock`.
static CACHE_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

fn cache_path() -> PathBuf {
    hermes_constants::home::get_hermes_home()
        .join("cache")
        .join(CACHE_FILENAME)
}

/// Stable hash of the connection-defining parts of an MCP server config.
pub fn config_fingerprint(config: &Value) -> String {
    let tools_filter = config
        .get("tools")
        .filter(|v| !v.is_null())
        .cloned()
        .unwrap_or_default();
    let tools_filter = if tools_filter.is_object() {
        tools_filter
    } else {
        Value::Object(Default::default())
    };
    let payload = json!({
        "command": config.get("command").filter(|v| !v.is_null()),
        "args": config.get("args").and_then(|v| v.as_array()).cloned().unwrap_or_default(),
        "url": config.get("url").filter(|v| !v.is_null()),
        "transport": config.get("transport").filter(|v| !v.is_null()),
        "tools_include": sorted_strings(&tools_filter, "include"),
        "tools_exclude": sorted_strings(&tools_filter, "exclude"),
    });
    // Python json.dumps(sort_keys=True, separators=(",", ":")) then sha256.
    let mut items: Vec<(String, Value)> = Vec::new();
    if let Value::Object(map) = payload {
        items = map.into_iter().collect();
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    let mut raw = String::new();
    raw.push('{');
    for (i, (k, v)) in items.iter().enumerate() {
        if i > 0 {
            raw.push(',');
        }
        raw.push('"');
        raw.push_str(&json_escape(k));
        raw.push('"');
        raw.push(':');
        raw.push_str(&compact_json(v));
    }
    raw.push('}');
    let digest = sha256_hex(raw.as_bytes());
    digest[..16].to_string()
}

fn sorted_strings(v: &Value, key: &str) -> Vec<String> {
    let mut out: Vec<String> = v
        .get(key)
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// Serialize like `json.dumps(v, ensure_ascii=True, separators=(",", ":"))`
/// (non-ASCII → \uXXXX escapes, compact separators, no spaces).
fn compact_json(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => (*b).to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('"');
            py_escape(s, &mut out);
            out.push('"');
            out
        }
        Value::Array(items) => {
            let mut out = String::from("[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&compact_json(item));
            }
            out.push(']');
            out
        }
        Value::Object(items) => {
            let mut entries: Vec<(String, &Value)> =
                items.iter().map(|(k, v)| (k.clone(), v)).collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut out = String::from("{");
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('"');
                py_escape(k, &mut out);
                out.push('"');
                out.push(':');
                out.push_str(&compact_json(v));
            }
            out.push('}');
            out
        }
    }
}

/// Python `ensure_ascii=True` string escaping: quotes/backslash/control
/// escaped literally, everything non-ASCII emitted as `\uXXXX`/`\UXXXXXXXX`.
fn py_escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) < 0x80 => out.push(c),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => {
                let cp = c as u32;
                let v = cp - 0x10000;
                let hi = 0xD800 + (v >> 10);
                let lo = 0xDC00 + (v & 0x3FF);
                out.push_str(&format!("\\u{:04x}\\u{:04x}", hi, lo));
            }
        }
    }
}

/// SHA-256 hex, matching `hashlib.sha256(...).hexdigest()` (16-char prefix
/// used by upstream `config_fingerprint`).
fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn load_all() -> Value {
    let path = cache_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Value::Object(Default::default());
    };
    // PARITY: upstream reads with utf-8-sig, so a BOM is stripped, not fatal.
    let body: &str = text.strip_prefix('\u{FEFF}').unwrap_or(text.as_str());
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(map)) => Value::Object(map),
        _ => Value::Object(Default::default()),
    }
}

fn save_all(data: &Value) {
    let path = cache_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = atomic_json_write(&path, data, 2, Some(0o600), false);
}

/// Return cached entry when fingerprint matches, else None.
pub fn get_cached_entry(server_name: &str, fingerprint: &str) -> Option<Value> {
    get_cached_entry_at(server_name, fingerprint, now_secs())
}

// PARITY: `get_cached_entry` with explicit clock (the `time.time` seam).
/// Entry older than a recorded TTL is a miss (re-probe instead of stale
/// manifest); entries without TTL never expire. Expiry is `age_ms >= ttl`
/// (`(now - written_at) * 1000.0 >= float(ttl_ms)`), both sides numeric
/// or the entry is TTL-less.
pub fn get_cached_entry_at(server_name: &str, fingerprint: &str, now: f64) -> Option<Value> {
    let _guard = CACHE_LOCK.lock().unwrap();
    let entry = load_all().get(server_name).cloned();
    let entry = entry?;
    if !entry.is_object() {
        return None;
    }
    if entry.get("fingerprint").and_then(Value::as_str) != Some(fingerprint) {
        return None;
    }
    let expired = match (
        entry.get("ttl_ms").and_then(Value::as_f64),
        entry.get("written_at").and_then(Value::as_f64),
    ) {
        (Some(ttl), Some(written)) => (now - written) * 1000.0 >= ttl,
        _ => false,
    };
    if expired {
        return None;
    }
    Some(entry)
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn has_cached_entry(server_name: &str, fingerprint: &str) -> bool {
    get_cached_entry(server_name, fingerprint).is_some()
}

/// Persist tool schemas after a successful live connect.
pub fn write_cache_entry(
    server_name: &str,
    fingerprint: &str,
    tools: Vec<Value>,
    utility_tools: Option<Vec<Value>>,
) {
    write_cache_entry_at(
        server_name,
        fingerprint,
        tools,
        utility_tools,
        None,
        None,
        now_secs(),
    );
}

/// Upstream-shaped write with implicit clock (`time.time` seam).
/// Mirrors `write_cache_entry(..., ttl_ms, cache_scope)` defaults.
pub fn write_cache_entry_full(
    server_name: &str,
    fingerprint: &str,
    tools: Vec<Value>,
    utility_tools: Option<Vec<Value>>,
    ttl_ms: Option<f64>,
    cache_scope: Option<&str>,
) {
    write_cache_entry_at(
        server_name,
        fingerprint,
        tools,
        utility_tools,
        ttl_ms,
        cache_scope,
        now_secs(),
    );
}

// PARITY: `write_cache_entry` with explicit clock. `ttl_ms`/`cache_scope`
/// are the server's SEP-2549 hints; `written_at` anchors expiry. TTL'd
/// entries ALWAYS rewrite (written_at must advance); TTL-less entries skip
/// the rewrite when byte-identical on disk.
pub fn write_cache_entry_at(
    server_name: &str,
    fingerprint: &str,
    tools: Vec<Value>,
    utility_tools: Option<Vec<Value>>,
    ttl_ms: Option<f64>,
    cache_scope: Option<&str>,
    now: f64,
) {
    let mut entry = json!({
        "fingerprint": fingerprint,
        "tools": tools,
        "utility_tools": utility_tools.unwrap_or_default(),
    });
    if let Some(ttl) = ttl_ms {
        entry["ttl_ms"] = json!(ttl);
        entry["written_at"] = json!(now);
    }
    if let Some(scope) = cache_scope {
        // PARITY: upstream `if cache_scope:` skips empty strings.
        if !scope.is_empty() {
            entry["cache_scope"] = json!(scope);
        }
    }
    let _guard = CACHE_LOCK.lock().unwrap();
    let mut data = load_all();
    if entry.get("written_at").is_none() && data.get(server_name) == Some(&entry) {
        return;
    }
    if let Value::Object(map) = &mut data {
        map.insert(server_name.to_string(), entry);
    }
    save_all(&data);
}

pub fn clear_cache_entry(server_name: &str) {
    let _guard = CACHE_LOCK.lock().unwrap();
    let mut data = load_all();
    if let Value::Object(map) = &mut data {
        if map.remove(server_name).is_some() {
            save_all(&data);
        }
    }
}

/// Return cached MCP tool dicts (name, description, inputSchema).
pub fn tools_from_cache_entry(entry: &Value) -> Vec<Value> {
    entry
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub fn utility_tools_from_cache_entry(entry: &Value) -> Vec<Value> {
    entry
        .get("utility_tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}
