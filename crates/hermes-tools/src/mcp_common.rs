//! Small pure helpers shared by the tools.mcp modules.
//!
//! PARITY: `tools/mcp/common.py` @ `a6d60ed` (197 LOC, whole module).
//!
//! Ports the stateless atoms every MCP module needs: the 1.x -> 2.x
//! `snake_case`/`camelCase` field read, the per-server tool-call timeout
//! precedence, reconnect-backoff jitter, credential redaction before text
//! reaches the model, `${...}` env-ref names, the empty-exception diagnostic,
//! child `PATH` prepending, numeric coercion with a floor, boolish parsing
//! with the shared desktop truth table, the single `enabled` reader/writers,
//! and the optional lifecycle seconds.
//!
//! DIVERGENCES (same names as upstream where they exist):
//! - `_OriginProxy` / `_core` / `_MISSING` are not ported. They exist only to
//!   dodge a Python circular import (`tools.mcp.client` <-> split modules)
//!   and to let `mock.patch("tools.mcp.client.X")` stay effective. Rust has
//!   no import-time side effects and sibling modules are independently
//!   addressable, so callers pass `serde_json::Value` maps directly. The
//!   `_MISSING`-as-default shape is `mcp_field_opt` returning `None`.
//! - Leading underscores are dropped per Rust convention (`_sanitize_error`
//!   -> `sanitize_error`); parity names are in each doc comment.
//! - `resolve_tool_timeout` reads `agent.deadline.resolve_timeout` upstream
//!   (config `timeouts:` > legacy env > default, platform-clamped). That
//!   crate is unported here, so the resolver is a seam:
//!   `set_resolve_timeout_hook` mirrors `resolve_timeout`; with no hook the
//!   upstream fail-open default (`DEFAULT_TOOL_TIMEOUT`) is returned. A
//!   panicking hook is caught and falls back, mirroring the upstream
//!   `except Exception` around the resolver.
//! - `jittered` uses the same time+tick xorshift the workspace uses in
//!   `hermes-utils::atomic` (no `rand` dependency); `jittered_with_unit`
//!   exposes the deterministic factor for tests.
//! - Warnings go through the `log` facade (`log::warn!` / `log::debug!`)
//!   instead of the module logger.

use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, OnceLock,
};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

/// PARITY: `_DEFAULT_TOOL_TIMEOUT` (upstream line 41). Seconds for tool calls.
pub const DEFAULT_TOOL_TIMEOUT: f64 = 300.0;

/// PARITY: `_BACKOFF_JITTER` (upstream line 62). +/-20%.
pub const BACKOFF_JITTER: f64 = 0.2;

/// Upstream `agent.deadline.resolve_timeout(key, default)` shape (already
/// clamped): `Some(seconds)` or `None` for unbounded/invalid.
pub type ResolveTimeoutHook = dyn Fn(&str, f64) -> Option<f64> + Send + Sync;

static RESOLVE_TIMEOUT_HOOK: OnceLock<Mutex<Option<Arc<ResolveTimeoutHook>>>> =
    OnceLock::new();

/// Install (or clear) the `agent.deadline.resolve_timeout` seam.
pub fn set_resolve_timeout_hook(hook: Option<Arc<ResolveTimeoutHook>>) {
    let cell = RESOLVE_TIMEOUT_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().expect("resolve timeout hook lock poisoned") = hook;
}

fn resolve_timeout_hook() -> Option<Arc<ResolveTimeoutHook>> {
    RESOLVE_TIMEOUT_HOOK
        .get()
        .and_then(|cell| cell.lock().ok())
        .and_then(|guard| guard.clone())
}

/// PARITY: `mcp_field` missing-marker. Upstream uses a unique `_MISSING`
/// sentinel so `None`/`False` values are returned, never replaced by the
/// default. Here `None` from `mcp_field_opt` is the marker.
pub fn mcp_field_opt(obj: &Value, snake: &str, camel: &str) -> Option<Value> {
    let map = obj.as_object()?;
    if let Some(value) = map.get(snake) {
        return Some(value.clone());
    }
    if let Some(value) = map.get(camel) {
        return Some(value.clone());
    }
    None
}

/// PARITY: `mcp_field(obj, snake, camel, default=None)`.
///
/// Reads an MCP model field across the 1.x -> 2.x rename to `snake_case`.
/// Presence (even `null`/`false`) wins; only a missing key falls back to
/// `default`. Pydantic aliases do not apply to attribute access upstream, so
/// a camel-only read on 2.x silently returns the default — the same reason
/// both spellings are probed here.
pub fn mcp_field(obj: &Value, snake: &str, camel: &str, default: Value) -> Value {
    mcp_field_opt(obj, snake, camel).unwrap_or(default)
}

/// PARITY: `_resolve_tool_timeout`.
///
/// Precedence: `mcp_servers.<name>.timeout` > `timeouts.mcp.tool_call`
/// (via the hook, platform-clamped) > the 300s default. A numeric
/// per-server value is returned directly without clamping, exactly as
/// upstream returns it.
pub fn resolve_tool_timeout(config: &Value) -> f64 {
    if let Some(timeout) = config.get("timeout") {
        if !timeout.is_null() {
            if let Some(n) = json_as_f64(timeout) {
                return n;
            }
            // Non-numeric per-server timeout: upstream would hand the raw
            // value downstream (a config error). The typed Rust surface
            // cannot carry it, so fall through to the global resolution.
        }
    }
    let hook = resolve_timeout_hook();
    match hook {
        None => DEFAULT_TOOL_TIMEOUT,
        Some(hook) => {
            let resolved =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    hook("mcp.tool_call", DEFAULT_TOOL_TIMEOUT)
                }));
            match resolved {
                Ok(Some(seconds)) => seconds,
                Ok(None) => DEFAULT_TOOL_TIMEOUT,
                Err(_) => {
                    log::debug!("mcp.tool_call timeout resolution failed; using default");
                    DEFAULT_TOOL_TIMEOUT
                }
            }
        }
    }
}

/// Numeric `serde_json::Value` as `f64` (`bool` excluded: upstream treats it
/// separately in `_safe_numeric`, and per-server timeouts are numbers).
fn json_as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

static JITTER_TICK: AtomicU64 = AtomicU64::new(0);

fn random_unit() -> f64 {
    let tick = JITTER_TICK.fetch_add(1, Ordering::SeqCst);
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ tick.wrapping_mul(0x9E37_79B9);
    let mut x = seed | 1;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    (x as f64) / (u64::MAX as f64)
}

/// PARITY: `_jittered(seconds)` with an explicit uniform `[0,1)` draw.
/// Factor is `(1-J) + unit*2J`; the product is floored at 0.
pub fn jittered_with_unit(seconds: f64, unit: f64) -> f64 {
    let factor = (1.0 - BACKOFF_JITTER) + unit * 2.0 * BACKOFF_JITTER;
    (seconds * factor).max(0.0)
}

/// PARITY: `_jittered(seconds)`. `seconds` with +/-20% uniform jitter,
/// floored at 0, so servers that lost the same backend do not retry in
/// lockstep.
pub fn jittered(seconds: f64) -> f64 {
    jittered_with_unit(seconds, random_unit())
}

static CREDENTIAL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)(?:ghp_[A-Za-z0-9_]{1,255}|sk-[A-Za-z0-9_-](?:\.?[A-Za-z0-9_-]){0,254}|Bearer\s+\S+|(?:token|key|API_KEY|password|secret)=[^\s&,;"']{1,255})"#,
    )
    .expect("mcp credential pattern")
});

/// PARITY: `_sanitize_error(text)`.
///
/// Replaces credential-like patterns with `[REDACTED]` before text reaches
/// the LLM, then strips invisible Unicode TAG chars.
pub fn sanitize_error(text: &str) -> String {
    let redacted = CREDENTIAL_RE.replace_all(text, "[REDACTED]");
    hermes_utils::text::strip_unicode_tags(&redacted)
}

/// PARITY: `_env_ref_name(ref)`.
///
/// Bare env-var name from a `${...}` body; strips a Cursor-style `env:`
/// prefix. Surrounding whitespace is ignored on both sides.
pub fn env_ref_name(body: &str) -> String {
    let trimmed = body.trim();
    if let Some(rest) = trimmed.strip_prefix("env:") {
        return rest.trim().to_string();
    }
    trimmed.to_string()
}

/// PARITY: `exact_mcp_identifier(value, what)`.
///
/// Returns `value` unchanged: a name/uri the server matches a later request
/// against must round-trip byte-exact, so a hidden TAG/bidi char in it is
/// logged rather than stripped (stripping would make the prompt, resource
/// or tool uncallable).
pub fn exact_mcp_identifier(value: &str, what: &str) -> String {
    if hermes_utils::text::strip_tool_metadata_text(value) != value {
        log::warn!(
            "MCP {what} {value:?} carries invisible characters; kept as-is (the server matches it)"
        );
    }
    value.to_string()
}

/// PARITY: `_exc_str(exc)`.
///
/// Non-empty string for an error: some exceptions carry no message, so fall
/// back to the `Debug` form (upstream `repr`) to keep diagnostics.
pub fn exc_str<E: std::fmt::Display + std::fmt::Debug>(exc: &E) -> String {
    let text = exc.to_string();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        format!("{exc:?}")
    } else {
        trimmed.to_string()
    }
}

fn path_separator() -> char {
    if cfg!(windows) { ';' } else { ':' }
}

/// PARITY: `_prepend_path(env, directory)`.
///
/// Prepends `directory` to env `PATH` when it is not already present.
/// Empty `PATH` segments are dropped; an empty `directory` leaves the map
/// unchanged.
pub fn prepend_path(
    env: &BTreeMap<String, String>,
    directory: &str,
) -> BTreeMap<String, String> {
    let mut updated = env.clone();
    if directory.is_empty() {
        return updated;
    }
    let sep = path_separator();
    let current = updated.get("PATH").cloned().unwrap_or_default();
    let mut parts: Vec<String> = current
        .split(sep)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    if !parts.iter().any(|part| part == directory) {
        parts.insert(0, directory.to_string());
    }
    let joined = parts.join(&sep.to_string());
    if joined.is_empty() {
        updated.insert("PATH".to_string(), directory.to_string());
    } else {
        updated.insert("PATH".to_string(), joined);
    }
    updated
}

/// PARITY: `_safe_numeric(value, default, coerce=int, minimum=1)`.
///
/// Coerces a config value (YAML strings included) to an integer, clamped to
/// `minimum`; `default` on failure or non-finite floats. `bool` follows
/// Python `int(True) == 1`. Strings trim before parsing; `null`/missing
/// (passed as `None`), arrays, and objects fall back to `default`.
pub fn safe_numeric_int(value: Option<&Value>, default: i64, minimum: i64) -> i64 {
    let result = match value {
        None | Some(Value::Null) => return default,
        Some(Value::Bool(b)) => i64::from(*b),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                if u <= i64::MAX as u64 {
                    u as i64
                } else {
                    return default;
                }
            } else if let Some(f) = n.as_f64() {
                if !f.is_finite() {
                    return default;
                }
                if f > i64::MAX as f64 || f < i64::MIN as f64 {
                    return default;
                }
                f.trunc() as i64
            } else {
                return default;
            }
        }
        Some(Value::String(s)) => match s.trim().parse::<i64>() {
            Ok(i) => i,
            Err(_) => return default,
        },
        Some(Value::Array(_)) | Some(Value::Object(_)) => return default,
    };
    result.max(minimum)
}

/// PARITY: `_safe_numeric(value, default, coerce=float, minimum=1)`.
///
/// Same contract as `safe_numeric_int` for floats: YAML strings parse,
/// non-finite floats and unparseable values fall back to `default`.
pub fn safe_numeric_float(value: Option<&Value>, default: f64, minimum: f64) -> f64 {
    let result = match value {
        None | Some(Value::Null) => return default,
        Some(Value::Bool(b)) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Some(Value::Number(n)) => match n.as_f64() {
            Some(f) if f.is_finite() => f,
            _ => return default,
        },
        Some(Value::String(s)) => match s.trim().parse::<f64>() {
            Ok(f) if f.is_finite() => f,
            _ => return default,
        },
        Some(Value::Array(_)) | Some(Value::Object(_)) => return default,
    };
    result.max(minimum)
}

/// PARITY: `_parse_boolish(value, default=True)`.
///
/// Parses a bool-like config value with safe fallback (YAML `0`/`1` are
/// numbers, not words). `null`/missing answers `default`; numbers answer by
/// `!= 0` (Python `bool(value)`, so `NaN` is true); strings match the
/// shared desktop table after trim+lowercase; anything else warns and
/// answers `default`.
pub fn parse_boolish(value: Option<&Value>, default: bool) -> bool {
    match value {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                default
            }
        }
        Some(Value::String(s)) => {
            let lowered = s.trim().to_lowercase();
            match lowered.as_str() {
                "true" | "1" | "yes" | "on" => true,
                "false" | "0" | "no" | "off" => false,
                _ => {
                    log::warn!(
                        "MCP config expected a boolean-ish value, got {value:?}; using default={default}"
                    );
                    default
                }
            }
        }
        Some(Value::Array(_)) | Some(Value::Object(_)) => {
            log::warn!(
                "MCP config expected a boolean-ish value, got {value:?}; using default={default}"
            );
            default
        }
    }
}

/// PARITY: `mcp_server_enabled(cfg)`.
///
/// Whether `mcp_servers.<name>` is on. The ONE reader of the `enabled` key:
/// absent, `null` or unparseable means on. A legacy `disabled: true`
/// (pre-v46 profile editor) also means off and wins over `enabled`.
pub fn mcp_server_enabled(cfg: &Value) -> bool {
    parse_boolish(cfg.get("enabled"), true)
        && !parse_boolish(cfg.get("disabled"), false)
}

/// PARITY: `write_mcp_server_enabled(cfg, on)`.
///
/// Switches `mcp_servers.<name>` on or off for every writer. A legacy
/// `disabled` is dropped in the same write: the reader above lets it win,
/// so leaving it would undo an enable.
pub fn write_mcp_server_enabled(cfg: &mut Value, on: bool) {
    if let Some(map) = cfg.as_object_mut() {
        map.insert("enabled".to_string(), Value::Bool(on));
        map.remove("disabled");
    }
}

/// PARITY: `drop_legacy_disabled_for_key(located)`.
///
/// A generic write of `mcp_servers.<name>.enabled` also drops the legacy
/// `disabled`, or an enable would not take. `parents` is the dotted path to
/// the written entry (e.g. `["mcp_servers", "my-server"]`); it mirrors the
/// upstream `_locate_nested` check (`key == "enabled"`, two parents, first
/// segment `mcp_servers`, entry a map). True when it dropped one.
pub fn drop_legacy_disabled_for_key(
    parents: &[&str],
    entry: &mut Value,
    key: &str,
) -> bool {
    if key != "enabled" || parents.len() != 2 || parents[0] != "mcp_servers" {
        return false;
    }
    match entry.as_object_mut() {
        // Upstream `pop("disabled", None) is not None`: a present `null`
        // removes the key yet still reports False.
        Some(map) => matches!(map.remove("disabled"), Some(v) if !v.is_null()),
        None => false,
    }
}

/// PARITY: `_get_lifecycle_seconds(config, key)`.
///
/// Optional positive lifecycle timeout from top-level/nested `lifecycle`
/// config. `0` disables (returns `None`); negatives and non-numbers are
/// warned about and ignored.
pub fn lifecycle_seconds(config: &Value, key: &str) -> Option<f64> {
    let mut raw = config.get(key);
    if raw.is_none() {
        if let Some(nested) = config.get("lifecycle").and_then(Value::as_object) {
            raw = nested.get(key);
        }
    }
    let raw = raw?;
    if raw.is_null() {
        return None;
    }
    let seconds = match raw {
        Value::Bool(b) => f64::from(*b as u8),
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => match s.trim().parse::<f64>() {
            Ok(f) => f,
            Err(_) => {
                log::warn!("MCP config {key} must be a number of seconds; ignoring {raw:?}");
                return None;
            }
        },
        Value::Array(_) | Value::Object(_) => {
            log::warn!("MCP config {key} must be a number of seconds; ignoring {raw:?}");
            return None;
        }
    };
    if !seconds.is_finite() {
        log::warn!("MCP config {key} must be a number of seconds; ignoring {raw:?}");
        return None;
    }
    if seconds < 0.0 {
        log::warn!("MCP config {key} must be positive; ignoring {raw:?}");
        return None;
    }
    if seconds == 0.0 {
        return None;
    }
    Some(seconds)
}
