//! Browser session cloud-provider resolution and `browser:` config knobs,
//! ported from `browser/session_cloud.py` @ a6d60ed (284 lines).
//!
//! `tools/browser_session_cloud.py` is a 34-line shim that forwards here;
//! this module ports the real behavior behind it.
//!
//! PARITY (upstream line refs): `DEFAULT_COMMAND_TIMEOUT` (22),
//! `command_timeout` floor 5 s (86-90), `inactivity_timeout` floor 30 s
//! (93-95), `chromium_args` comma/newline split (98-104), `executable_path`
//! trim (107-109), `user_data_dir` `~`-expansion and HERMES_HOME anchoring
//! (112-123), engine normalization with `chrome` accepted as `auto` and
//! unknown engines warned down to `auto` (126-136), `_truthy` via
//! `is_truthy_value` (82-83), `headed` (139-141), `auto_local_for_private_urls`
//! default true with plain `bool` coercion (144-148), `use_real_profile`
//! plain-`bool` consent read on every call (150-154), `allow_private_urls`
//! default false via `_truthy` (156-159), explicit-provider `ValueError`
//! message via `selection_error` (180-196), `nous` served by the Browser Use
//! provider (228), `local`/`camofox` meaning no CDP provider (225),
//! `browser_backend_name` precedence CDP > local engine > provider >
//! configured engine (270-283), `is_local_backend` (256-267).
//!
//! DOCUMENTED DIVERGENCES:
//! - No process-global memo/provider caches (`_memo_slots`,
//!   `_cached_providers`, `reset_caches`): caching is the caller's job.
//!   Every function here is pure over its inputs.
//! - No config-file reads (`browser_section`, `browser_cfg` need
//!   `hermes_cli.config_effective`, unported): callers pass the
//!   already-read `browser:` section values in.
//! - Provider resolution stops at key classification
//!   ([`classify_cloud_selection`]): plugin discovery, the provider
//!   registry, credential auto-detect, and instantiation need the live
//!   plugin runtime (`agent.browser_registry`, `plugins/*`, unported) and
//!   would be mock code here. [`explicit_provider_error`] renders the exact
//!   upstream unregistered-name `ValueError` text.
//! - `reset_caches` has no equivalent: there is nothing cached.

use std::path::Path;

use serde_json::Value;

/// `browser.command_timeout` default and Chromium launch-timeout floor base
/// (upstream lines 22, 86-90).
pub const DEFAULT_COMMAND_TIMEOUT: i64 = 30;
/// `browser.command_timeout` is floored at 5 s (upstream line 90).
pub const COMMAND_TIMEOUT_FLOOR: i64 = 5;
/// `browser.inactivity_timeout` floor: no instant reaping (upstream line 95).
pub const INACTIVITY_TIMEOUT_FLOOR: i64 = 30;
/// Valid `browser.engine` values (upstream line 23).
pub const VALID_ENGINES: [&str; 2] = ["auto", "lightpanda"];

/// Upstream `utils/env.py` `TRUTHY_STRINGS` (8).
const TRUTHY_STRINGS: [&str; 4] = ["1", "true", "yes", "on"];

/// `utils.is_truthy_value(value, default)`: `None` gives the default, strings
/// match the truthy set case-insensitively, everything else follows `bool()`.
/// Upstream `utils/env.py:11-17`.
fn truthy(value: Option<&Value>, default: bool) -> bool {
    match value {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => TRUTHY_STRINGS.contains(&s.trim().to_lowercase().as_str()),
        Some(other) => python_truthy(other),
    }
}

/// Python `bool(value)` over a JSON value: null/false/zero/empty are false.
fn python_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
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
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `browser.command_timeout` floored at 5 s; absent or unparseable gives 30.
/// Upstream lines 86-90 (`int(v)` raises on garbage, caught by `browser_cfg`).
pub fn command_timeout(value: Option<&Value>) -> i64 {
    match value {
        None | Some(Value::Null) => DEFAULT_COMMAND_TIMEOUT,
        Some(Value::Number(n)) => {
            let v = n.as_i64().or_else(|| n.as_f64().map(|f| f as i64));
            match v {
                Some(v) => v.max(COMMAND_TIMEOUT_FLOOR),
                None => DEFAULT_COMMAND_TIMEOUT,
            }
        }
        Some(Value::String(s)) => match s.trim().parse::<i64>() {
            Ok(v) => v.max(COMMAND_TIMEOUT_FLOOR),
            Err(_) => DEFAULT_COMMAND_TIMEOUT,
        },
        Some(Value::Bool(b)) => (*b as i64).max(COMMAND_TIMEOUT_FLOOR),
        Some(_) => DEFAULT_COMMAND_TIMEOUT,
    }
}

/// `browser.inactivity_timeout` floored at 30 s; absent or unparseable keeps
/// the caller's default. Upstream lines 93-95.
pub fn inactivity_timeout(value: Option<&Value>, default: i64) -> i64 {
    match value {
        None | Some(Value::Null) => default,
        Some(Value::Number(n)) => {
            let v = n.as_i64().or_else(|| n.as_f64().map(|f| f as i64));
            match v {
                Some(v) => v.max(INACTIVITY_TIMEOUT_FLOOR),
                None => default,
            }
        }
        Some(Value::String(s)) => match s.trim().parse::<i64>() {
            Ok(v) => v.max(INACTIVITY_TIMEOUT_FLOOR),
            Err(_) => default,
        },
        Some(Value::Bool(b)) => (*b as i64).max(INACTIVITY_TIMEOUT_FLOOR),
        Some(_) => default,
    }
}

/// `browser.chromium_args`: a string splits on newlines and commas, a list
/// contributes its entries; blanks drop out. Upstream lines 98-104.
pub fn chromium_args(value: Option<&Value>) -> Vec<String> {
    match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => s
            .replace('\n', ",")
            .split(',')
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(s) => s.trim().to_string(),
                Value::Null => String::new(),
                other => other.to_string().trim().to_string(),
            })
            .filter(|part| !part.is_empty())
            .collect(),
        Some(_) => Vec::new(),
    }
}

/// `browser.executable_path` trimmed ("" = the packaged Chromium).
/// Upstream lines 107-109 (`str(v or "").strip()`: falsy values give "").
pub fn executable_path(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(v) if !python_truthy(v) => String::new(),
        Some(Value::Bool(_)) => "True".to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(_) => String::new(),
    }
}

/// Resolve `browser.user_data_dir` against an explicit Hermes home: ""
/// stays "" (fresh profile per session), `~` expands, absolute paths pass
/// through, relative paths anchor at the profile's home. Upstream lines
/// 112-123.
pub fn resolve_user_data_dir(raw: &str, home: &Path) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let expanded = if trimmed == "~" {
        home.to_path_buf()
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        home.join(rest)
    } else {
        Path::new(trimmed).to_path_buf()
    };
    if expanded.is_absolute() {
        return expanded.to_string_lossy().into_owned();
    }
    home.join(expanded).to_string_lossy().into_owned()
}

/// [`resolve_user_data_dir`] against the process Hermes home.
pub fn user_data_dir(raw: &str) -> String {
    resolve_user_data_dir(raw, &hermes_constants::get_hermes_home())
}

/// Normalize `browser.engine`: `auto` or `lightpanda`; `chrome` is accepted
/// as `auto`; blank or unknown falls back to `auto` (upstream warns).
/// Upstream lines 126-136.
pub fn normalize_browser_engine(raw: &str) -> String {
    let engine = raw.trim().to_lowercase();
    let engine = engine.as_str();
    if engine.is_empty() || engine == "chrome" {
        return "auto".to_string();
    }
    if VALID_ENGINES.contains(&engine) {
        return engine.to_string();
    }
    "auto".to_string()
}

/// `browser.headed` via `is_truthy_value`, default false. Upstream 139-141.
pub fn headed_enabled(value: Option<&Value>) -> bool {
    truthy(value, false)
}

/// `browser.allow_private_urls` via `is_truthy_value`, default false
/// (SSRF guard on). Upstream lines 156-159.
pub fn allow_private_urls_enabled(value: Option<&Value>) -> bool {
    truthy(value, false)
}

/// `browser.auto_local_for_private_urls`, default true, plain-`bool`
/// coercion (a non-empty string, even `"false"`, is true — upstream
/// passes `bool`, not `_truthy`). Upstream lines 144-148.
pub fn auto_local_for_private_urls(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(v) => python_truthy(v),
    }
}

/// Real-profile consent, read on every call with plain-`bool` coercion.
/// Upstream lines 150-154.
pub fn use_real_profile(value: Option<&Value>) -> bool {
    match value {
        None => false,
        Some(v) => python_truthy(v),
    }
}

/// What a normalized `cloud_provider` key resolves to before any I/O.
/// Upstream lines 215-235.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudSelection {
    /// No `cloud_provider` key written: auto-detect from credentials.
    AutoDetect,
    /// Explicit `local`/`camofox`: browse locally, never a CDP provider.
    Local,
    /// Explicit provider name (`nous` already mapped to `browser-use`).
    Explicit(String),
    /// An empty selection was written: no provider and no auto-detect.
    Empty,
}

/// Map the managed Nous subscription onto its serving provider.
/// Upstream line 228.
pub fn map_managed_provider_key(normalized_key: &str) -> &str {
    if normalized_key == "nous" {
        "browser-use"
    } else {
        normalized_key
    }
}

/// Classify a `cloud_provider` selection. `has_key` is whether the
/// `browser:` section contains the key at all; `normalized_key` is the
/// value already run through `normalize_browser_cloud_provider`
/// (`None`/blank normalize to `"local"`). Upstream lines 215-235.
pub fn classify_cloud_selection(has_key: bool, normalized_key: &str) -> CloudSelection {
    if !has_key {
        return CloudSelection::AutoDetect;
    }
    if normalized_key == "local" || normalized_key == "camofox" {
        return CloudSelection::Local;
    }
    if normalized_key.is_empty() {
        return CloudSelection::Empty;
    }
    CloudSelection::Explicit(map_managed_provider_key(normalized_key).to_string())
}

/// The `ValueError` text for an explicitly configured but unregistered
/// provider name (never a silent reroute to auto-detect). Upstream lines
/// 180-196; the message shape is `tool_backend_helpers.selection_error`.
pub fn explicit_provider_error(provider_key: &str) -> String {
    crate::tool_backend_helpers::selection_error(
        "browser",
        &format!("'{provider_key}'"),
        "no registered browser plugin has that name (install the corresponding plugin or fix the config key spelling)",
    )
}

/// Shared-metrics backend label in session-creation precedence: CDP override
/// > local engine that served the call > cloud provider > configured engine.
/// Config reads only, no network I/O. Upstream lines 270-283.
pub fn browser_backend_name(
    cdp_override: &str,
    local_engine: Option<&str>,
    cloud_provider_name: Option<&str>,
    engine: &str,
) -> String {
    if !cdp_override.trim().is_empty() {
        return "cdp".to_string();
    }
    if let Some(local) = local_engine {
        if !local.is_empty() {
            return local.to_string();
        }
    }
    if let Some(provider) = cloud_provider_name {
        if provider.is_empty() {
            return "other".to_string();
        }
        return provider.to_string();
    }
    if normalize_browser_engine(engine) == "lightpanda" {
        return "lightpanda".to_string();
    }
    "local".to_string()
}

/// True when the browser runs locally AND the terminal is local too: SSRF
/// protection matters only when the browser reaches networks the terminal
/// cannot. A CDP override is never trusted as local. Upstream lines 256-267.
pub fn is_local_backend(
    cdp_override: &str,
    cloud_provider_present: bool,
    terminal_env: &str,
) -> bool {
    if !cdp_override.trim().is_empty() || cloud_provider_present {
        return false;
    }
    matches!(
        terminal_env.trim().to_lowercase().as_str(),
        "local" | ""
    )
}
