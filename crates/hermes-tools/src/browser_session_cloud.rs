//! Browser config knobs and cloud provider resolution.
//!
//! PARITY: `browser/session_cloud.py` @ a6d60ed (whole module, 284 lines).
//! Every config read is profile-scoped: under a routed profile
//! (`HERMES_HOME` override) the cached slots are bypassed or keyed by the
//! active home, so one profile's engine / headed / private-URL policy never
//! reaches another.
//!
//! DEFERRED SEAMS (unported subsystems; each degrades exactly like the
//! upstream `except` path):
//! - `hermes_cli.config_effective.load_user_config_effective` (P3 CLI crate):
//!   [`browser_section`] reads the [`set_browser_section_for_test`] override
//!   (keyed by active home); with no override it returns `{}` — the upstream
//!   "absent section" shape, not a fabricated default.
//! - `hermes_constants.hermes_home_key`: the memo / provider key is
//!   `get_hermes_home().to_string_lossy()` (caller-visible until the helper
//!   lands; same fallback `tool_result_storage` uses).
//! - `agent.browser_registry` (`registry_generation`, `get_provider`) and
//!   `hermes_cli.plugins._ensure_plugins_discovered`: the in-process
//!   [`register_cloud_provider_for_test`] map + [`set_registry_generation_for_test`]
//!   stand in; unknown explicit names raise [`crate::tool_backend_helpers::selection_error`]
//!   (`ValueError` upstream), transient instantiation failures yield `None`
//!   so the next call retries.
//! - `plugins.browser.browser_use` / `browserbase` auto-detect: the
//!   [`set_autodetect_providers_for_test`] list stands in (ordered, first
//!   wins); empty by default so auto-detect yields `None`.
//! - `browser.session_cdp.get_cdp_override_raw`: [`set_cdp_override_raw_for_test`]
//!   stands in; default reads `BROWSER_CDP_URL` env (trimmed) like the
//!   secret-scope fallback.
//! - `terminal_backends.terminal_scope.terminal_env`: [`set_terminal_env_for_test`]
//!   stands in; default reads process env `TERMINAL_ENV`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use once_cell::sync::Lazy;
use serde_json::Value;

/// PARITY: `DEFAULT_COMMAND_TIMEOUT` (upstream line 22).
pub const DEFAULT_COMMAND_TIMEOUT: i64 = 30;

/// PARITY: `_VALID_ENGINES` (upstream line 23).
const VALID_ENGINES: [&str; 2] = ["auto", "lightpanda"];

// ── test / seam overrides ────────────────────────────────────────────────────

thread_local! {
    /// `browser:` section override, keyed by active home (stands in for
    /// `load_user_config_effective().get("browser")`).
    static SECTION_OVERRIDE: RefCell<HashMap<String, Option<Value>>> =
        const { RefCell::new(HashMap::new()) };
    /// CDP-override seam (stands in for `browser.session_cdp`).
    static CDP_OVERRIDE: RefCell<Option<Option<String>>> = const { RefCell::new(None) };
    /// Terminal-env seam (stands in for `terminal_backends.terminal_scope`).
    static TERMINAL_ENV_OVERRIDE: RefCell<Option<Option<String>>> =
        const { RefCell::new(None) };
    /// Simulates a broken provider plugin (`get_provider` raising).
    static PROVIDER_FAILS: RefCell<bool> = const { RefCell::new(false) };
}

/// Feed the `browser:` section for the active home (P3 config crate seam).
///
/// `None` clears the override for the active home (falls back to `{}`).
#[doc(hidden)]
pub fn set_browser_section_for_test(section: Option<Value>) {
    let home = home_key();
    SECTION_OVERRIDE.with(|slot| {
        slot.borrow_mut().insert(home, section);
    });
}

/// Feed the `browser:` section for an explicit home key.
#[doc(hidden)]
pub fn set_browser_section_for_home_for_test(home: &str, section: Option<Value>) {
    SECTION_OVERRIDE.with(|slot| {
        slot.borrow_mut().insert(home.to_string(), section);
    });
}

#[doc(hidden)]
pub fn clear_browser_sections_for_test() {
    SECTION_OVERRIDE.with(|slot| slot.borrow_mut().clear());
}

/// Install (or clear with `None`) the CDP-override seam.
#[doc(hidden)]
pub fn set_cdp_override_raw_for_test(value: Option<String>) {
    CDP_OVERRIDE.with(|slot| *slot.borrow_mut() = Some(value));
}

#[doc(hidden)]
pub fn clear_cdp_override_for_test() {
    CDP_OVERRIDE.with(|slot| *slot.borrow_mut() = None);
}

/// Install (or clear with `None`) the `TERMINAL_ENV` seam.
#[doc(hidden)]
pub fn set_terminal_env_for_test(value: Option<String>) {
    TERMINAL_ENV_OVERRIDE.with(|slot| *slot.borrow_mut() = Some(value));
}

#[doc(hidden)]
pub fn clear_terminal_env_for_test() {
    TERMINAL_ENV_OVERRIDE.with(|slot| *slot.borrow_mut() = None);
}

/// Simulate (`true`) or clear (`false`) a transient provider-instantiation failure.
#[doc(hidden)]
pub fn set_provider_instantiation_fails_for_test(fails: bool) {
    PROVIDER_FAILS.with(|slot| *slot.borrow_mut() = fails);
}

// ── home / memo / provider state ─────────────────────────────────────────────

fn home_key() -> String {
    hermes_constants::get_hermes_home()
        .to_string_lossy()
        .into_owned()
}

fn memo_store_i64() -> &'static Mutex<HashMap<String, HashMap<String, i64>>> {
    static STORE: Lazy<Mutex<HashMap<String, HashMap<String, i64>>>> =
        Lazy::new(|| Mutex::new(HashMap::new()));
    &STORE
}

fn memo_store_string() -> &'static Mutex<HashMap<String, HashMap<String, String>>> {
    static STORE: Lazy<Mutex<HashMap<String, HashMap<String, String>>>> =
        Lazy::new(|| Mutex::new(HashMap::new()));
    &STORE
}

fn memo_store_bool() -> &'static Mutex<HashMap<String, HashMap<String, bool>>> {
    static STORE: Lazy<Mutex<HashMap<String, HashMap<String, bool>>>> =
        Lazy::new(|| Mutex::new(HashMap::new()));
    &STORE
}

fn memo_get_i64(name: &str, home: &str) -> Option<i64> {
    memo_store_i64()
        .lock()
        .unwrap()
        .get(name)
        .and_then(|slot| slot.get(home))
        .copied()
}

fn memo_put_i64(name: &str, home: &str, value: i64) {
    memo_store_i64()
        .lock()
        .unwrap()
        .entry(name.to_string())
        .or_default()
        .insert(home.to_string(), value);
}

fn memo_get_string(name: &str, home: &str) -> Option<String> {
    memo_store_string()
        .lock()
        .unwrap()
        .get(name)
        .and_then(|slot| slot.get(home))
        .cloned()
}

fn memo_put_string(name: &str, home: &str, value: String) {
    memo_store_string()
        .lock()
        .unwrap()
        .entry(name.to_string())
        .or_default()
        .insert(home.to_string(), value);
}

fn memo_get_bool(name: &str, home: &str) -> Option<bool> {
    memo_store_bool()
        .lock()
        .unwrap()
        .get(name)
        .and_then(|slot| slot.get(home))
        .copied()
}

fn memo_put_bool(name: &str, home: &str, value: bool) {
    memo_store_bool()
        .lock()
        .unwrap()
        .entry(name.to_string())
        .or_default()
        .insert(home.to_string(), value);
}

/// Cloud browser provider handle (name-only surface this module needs).
///
/// The full provider (session creation, availability probe) lives in the
/// unported plugin tree; this module only routes on identity, exactly like
/// `browser_backend_name` reading `provider.name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudProvider {
    pub name: String,
}

impl CloudProvider {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
        }
    }
}

fn provider_registry() -> &'static Mutex<HashMap<String, CloudProvider>> {
    static REGISTRY: Lazy<Mutex<HashMap<String, CloudProvider>>> =
        Lazy::new(|| Mutex::new(HashMap::new()));
    &REGISTRY
}

fn registry_generation_cell() -> &'static Mutex<u64> {
    static GEN: Lazy<Mutex<u64>> = Lazy::new(|| Mutex::new(0));
    &GEN
}

fn cached_providers(
) -> &'static Mutex<HashMap<(String, u64), Option<CloudProvider>>> {
    static CACHE: Lazy<Mutex<HashMap<(String, u64), Option<CloudProvider>>>> =
        Lazy::new(|| Mutex::new(HashMap::new()));
    &CACHE
}

fn autodetect_providers() -> &'static Mutex<Vec<CloudProvider>> {
    static LIST: Lazy<Mutex<Vec<CloudProvider>>> = Lazy::new(|| Mutex::new(Vec::new()));
    &LIST
}

/// Register an explicit cloud provider by name (agent registry seam).
#[doc(hidden)]
pub fn register_cloud_provider_for_test(name: &str) {
    provider_registry().lock().unwrap().insert(
        name.to_string(),
        CloudProvider::new(name),
    );
    let mut gen = registry_generation_cell().lock().unwrap();
    *gen = gen.wrapping_add(1);
}

#[doc(hidden)]
pub fn clear_cloud_providers_for_test() {
    provider_registry().lock().unwrap().clear();
    autodetect_providers().lock().unwrap().clear();
    *registry_generation_cell().lock().unwrap() = 0;
    PROVIDER_FAILS.with(|slot| *slot.borrow_mut() = false);
}

/// Install the ordered auto-detect list (first entry wins).
#[doc(hidden)]
pub fn set_autodetect_providers_for_test(names: &[&str]) {
    *autodetect_providers().lock().unwrap() =
        names.iter().map(|n| CloudProvider::new(n)).collect();
}

/// Set the registry generation directly (multiplex reload seam).
#[doc(hidden)]
pub fn set_registry_generation_for_test(generation: u64) {
    *registry_generation_cell().lock().unwrap() = generation;
}

// ── value coercion (upstream `is_truthy_value` / `bool()`) ───────────────────

const TRUTHY_STRINGS: [&str; 4] = ["1", "true", "yes", "on"];

fn is_truthy_value_json(value: &Value, default: bool) -> bool {
    match value {
        Value::Null => default,
        Value::Bool(b) => *b,
        Value::String(s) => TRUTHY_STRINGS.contains(&s.trim().to_lowercase().as_str()),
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
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// PARITY: Python `bool(value)` — empty string / 0 / empty containers are
/// false; the string `"false"` is true (non-empty).
fn python_bool(value: &Value) -> bool {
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

fn parse_int_value(value: &Value) -> Result<i64, ()> {
    match value {
        Value::Null => Err(()),
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).map_err(|_| ())
            } else if let Some(f) = n.as_f64() {
                Ok(f.trunc() as i64)
            } else {
                Err(())
            }
        }
        Value::String(s) => s.trim().parse::<i64>().map_err(|_| ()),
        Value::Array(_) | Value::Object(_) => Err(()),
    }
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        // PARITY: Python `str(True)` is `"True"`, not `"true"`.
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(_) | Value::Object(_) => String::new(),
    }
}

// ── config reads ─────────────────────────────────────────────────────────────

/// PARITY: `browser_section` (upstream lines 35-40): the active profile's
/// `browser:` mapping; `{}` when absent or not an object.
pub fn browser_section() -> Value {
    let home = home_key();
    let overridden = SECTION_OVERRIDE.with(|slot| slot.borrow().get(&home).cloned().flatten());
    match overridden {
        Some(Value::Object(map)) => Value::Object(map),
        Some(_) => Value::Object(Default::default()),
        None => Value::Object(Default::default()),
    }
}

fn section_get(section: &Value, key: &str) -> Option<Value> {
    section.get(key).cloned()
}

/// PARITY: `reset_caches` (upstream lines 69-79).
pub fn reset_caches(home_key_param: Option<&str>) {
    match home_key_param {
        None => {
            memo_store_i64().lock().unwrap().clear();
            memo_store_string().lock().unwrap().clear();
            memo_store_bool().lock().unwrap().clear();
            cached_providers().lock().unwrap().clear();
        }
        Some(home) => {
            for slot in memo_store_i64().lock().unwrap().values_mut() {
                slot.remove(home);
            }
            for slot in memo_store_string().lock().unwrap().values_mut() {
                slot.remove(home);
            }
            for slot in memo_store_bool().lock().unwrap().values_mut() {
                slot.remove(home);
            }
            cached_providers()
                .lock()
                .unwrap()
                .retain(|(h, _), _| h != home);
        }
    }
}

#[doc(hidden)]
pub fn reset_all_for_test() {
    reset_caches(None);
    clear_browser_sections_for_test();
    clear_cdp_override_for_test();
    clear_terminal_env_for_test();
}

// ── typed config getters ─────────────────────────────────────────────────────

/// PARITY: `command_timeout` (upstream lines 86-90): floor of 5 s.
pub fn command_timeout() -> i64 {
    // A routed profile always recomputes (upstream `_memo` early return).
    let routed = hermes_constants::get_hermes_home_override().is_some();
    let home = home_key();
    if !routed {
        if let Some(cached) = memo_get_i64("command_timeout", &home) {
            return cached;
        }
    }
    let section = browser_section();
    let value = match section_get(&section, "command_timeout") {
        None => DEFAULT_COMMAND_TIMEOUT,
        Some(Value::Null) => DEFAULT_COMMAND_TIMEOUT,
        Some(v) => parse_int_value(&v).map(|n| n.max(5)).unwrap_or_else(|_| {
            log::debug!("Could not read browser.command_timeout");
            DEFAULT_COMMAND_TIMEOUT
        }),
    };
    if !routed {
        memo_put_i64("command_timeout", &home, value);
    }
    value
}

/// PARITY: `inactivity_timeout` (upstream lines 93-95): 30 s floor, unmemoized.
pub fn inactivity_timeout(default: i64) -> i64 {
    let section = browser_section();
    match section_get(&section, "inactivity_timeout") {
        None => default,
        Some(Value::Null) => default,
        Some(v) => parse_int_value(&v).map(|n| n.max(30)).unwrap_or_else(|_| {
            log::debug!("Could not read browser.inactivity_timeout");
            default
        }),
    }
}

/// PARITY: `chromium_args` (upstream lines 98-104).
pub fn chromium_args() -> Vec<String> {
    let section = browser_section();
    let Some(raw) = section_get(&section, "chromium_args") else {
        return Vec::new();
    };
    if raw.is_null() {
        return Vec::new();
    }
    if let Value::String(s) = &raw {
        let joined = s.replace('\n', ",");
        return joined
            .split(',')
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect();
    }
    match raw {
        Value::Array(items) => items
            .iter()
            .map(|v| match v {
                Value::String(s) => s.trim().to_string(),
                Value::Null => String::new(),
                // PARITY: Python `str(True)` is `"True"`.
                Value::Bool(true) => "True".to_string(),
                Value::Bool(false) => "False".to_string(),
                Value::Number(n) => n.to_string(),
                Value::Array(_) | Value::Object(_) => String::new(),
            })
            .filter(|part| !part.trim().is_empty())
            .map(|part| part.trim().to_string())
            .collect(),
        _ => {
            log::debug!("Could not read browser.chromium_args");
            Vec::new()
        }
    }
}

/// PARITY: `executable_path` (upstream lines 107-109).
pub fn executable_path() -> String {
    let section = browser_section();
    match section_get(&section, "executable_path") {
        None | Some(Value::Null) => String::new(),
        // PARITY: `str(v or "")`: falsy values coerce to "".
        Some(v) => {
            if !python_bool(&v) {
                String::new()
            } else {
                value_to_string(&v).trim().to_string()
            }
        }
    }
}

/// PARITY: `user_data_dir` (upstream lines 112-124).
pub fn user_data_dir() -> String {
    let section = browser_section();
    let raw = match section_get(&section, "user_data_dir") {
        None | Some(Value::Null) => String::new(),
        Some(v) => {
            if python_bool(&v) {
                value_to_string(&v).trim().to_string()
            } else {
                String::new()
            }
        }
    };
    if raw.is_empty() {
        return String::new();
    }
    let expanded = shellexpand::tilde(&raw).into_owned();
    let path = Path::new(&expanded);
    if path.is_absolute() {
        return expanded;
    }
    hermes_constants::get_hermes_home()
        .join(path)
        .to_string_lossy()
        .into_owned()
}

/// PARITY: `get_browser_engine` (upstream lines 126-136).
pub fn get_browser_engine() -> String {
    let routed = hermes_constants::get_hermes_home_override().is_some();
    let home = home_key();
    if !routed {
        if let Some(cached) = memo_get_string("engine", &home) {
            return cached;
        }
    }
    let section = browser_section();
    let raw = section_get(&section, "engine");
    let mut engine = match raw {
        None => "auto".to_string(),
        Some(v) => {
            if !python_bool(&v) {
                "auto".to_string()
            } else {
                let s = value_to_string(&v);
                if s.trim().is_empty() {
                    "auto".to_string()
                } else {
                    s.trim().to_lowercase()
                }
            }
        }
    };
    if engine == "chrome" {
        engine = "auto".to_string();
    } else if !VALID_ENGINES.contains(&engine.as_str()) {
        log::warn!("Unknown browser engine {engine:?} (valid: {})", VALID_ENGINES.join(", "));
        engine = "auto".to_string();
    }
    if !routed {
        memo_put_string("engine", &home, engine.clone());
    }
    engine
}

/// PARITY: `is_headed_mode` (upstream lines 139-141).
pub fn is_headed_mode() -> bool {
    let routed = hermes_constants::get_hermes_home_override().is_some();
    let home = home_key();
    if !routed {
        if let Some(cached) = memo_get_bool("headed", &home) {
            return cached;
        }
    }
    let section = browser_section();
    let value = match section_get(&section, "headed") {
        None => false,
        Some(v) => is_truthy_value_json(&v, false),
    };
    if !routed {
        memo_put_bool("headed", &home, value);
    }
    value
}

/// PARITY: `auto_local_for_private_urls` (upstream lines 144-148, default true).
pub fn auto_local_for_private_urls() -> bool {
    let routed = hermes_constants::get_hermes_home_override().is_some();
    let home = home_key();
    if !routed {
        if let Some(cached) = memo_get_bool("auto_local", &home) {
            return cached;
        }
    }
    let section = browser_section();
    let value = match section_get(&section, "auto_local_for_private_urls") {
        None => true,
        Some(v) => python_bool(&v),
    };
    if !routed {
        memo_put_bool("auto_local", &home, value);
    }
    value
}

/// PARITY: `use_real_profile` (upstream lines 151-154): consent switch, never memoized.
pub fn use_real_profile() -> bool {
    let section = browser_section();
    match section_get(&section, "use_real_profile") {
        None | Some(Value::Null) => false,
        Some(v) => python_bool(&v),
    }
}

/// PARITY: `allow_private_urls` (upstream lines 157-159, default false).
pub fn allow_private_urls() -> bool {
    let routed = hermes_constants::get_hermes_home_override().is_some();
    let home = home_key();
    if !routed {
        if let Some(cached) = memo_get_bool("allow_private_urls", &home) {
            return cached;
        }
    }
    let section = browser_section();
    let value = match section_get(&section, "allow_private_urls") {
        None => false,
        Some(v) => is_truthy_value_json(&v, false),
    };
    if !routed {
        memo_put_bool("allow_private_urls", &home, value);
    }
    value
}

// ── cloud provider ───────────────────────────────────────────────────────────

fn registry_generation() -> u64 {
    *registry_generation_cell().lock().unwrap()
}

fn ensure_browser_plugins_loaded() {
    // Plugin discovery failure must never break browsing (upstream debug only).
    log::debug!("browser plugin discovery (deferred seam: registry map)");
}

fn normalize_provider_key(value: &Value) -> String {
    // Mirrors `normalize_browser_cloud_provider(str(value or "local"))`:
    // falsy config values select "local".
    if !python_bool(value) {
        return "local".to_string();
    }
    let s = match value {
        Value::String(s) => s.trim().to_lowercase(),
        Value::Bool(b) => b.to_string().to_lowercase(),
        Value::Number(n) => n.to_string().trim().to_lowercase(),
        Value::Null => String::new(),
        Value::Array(_) | Value::Object(_) => String::new(),
    };
    let s = s.trim().to_string();
    if s.is_empty() {
        "local".to_string()
    } else {
        s
    }
}

fn instantiate_explicit_provider(provider_key: &str) -> Result<Option<CloudProvider>, String> {
    ensure_browser_plugins_loaded();
    if PROVIDER_FAILS.with(|slot| *slot.borrow()) {
        log::warn!("Failed to instantiate cloud_provider {provider_key:?}; will retry on next call");
        return Ok(None);
    }
    let found = provider_registry()
        .lock()
        .unwrap()
        .get(provider_key)
        .cloned();
    match found {
        Some(provider) => Ok(Some(provider)),
        None => Err(crate::tool_backend_helpers::selection_error(
            "browser",
            &format!("'{provider_key}'"),
            "no registered browser plugin has that name (install the corresponding plugin or fix the config key spelling)",
        )),
    }
}

fn autodetect_provider() -> Option<CloudProvider> {
    // Third-party plugins are only reachable through an explicit
    // `browser.cloud_provider`; the seam list is already availability-filtered.
    autodetect_providers().lock().unwrap().first().cloned()
}

fn read_provider_key() -> Option<String> {
    let section = browser_section();
    let has_key = section
        .as_object()
        .map(|map| map.contains_key("cloud_provider"))
        .unwrap_or(false);
    if !has_key {
        return None;
    }
    let value = section.get("cloud_provider").cloned().unwrap_or(Value::Null);
    // `normalize_browser_cloud_provider(section.get(...))` never throws for
    // JSON values (int/str coercion is total); keep the upstream try shape by
    // degrading an unstringifiable container to "local".
    Some(normalize_provider_key(&value))
}

fn resolve_provider_uncached() -> Result<(Option<CloudProvider>, bool), String> {
    let provider_key = read_provider_key();
    match provider_key {
        None => {
            let resolved = autodetect_provider();
            let definitive = resolved.is_some();
            Ok((resolved, definitive))
        }
        Some(key) => {
            if key == "local" || key == "camofox" {
                return Ok((None, true));
            }
            let mut key = key;
            if key == "nous" {
                key = "browser-use".to_string();
            }
            if !key.is_empty() {
                let resolved = instantiate_explicit_provider(&key)?;
                let definitive = resolved.is_some();
                return Ok((resolved, definitive));
            }
            Ok((None, false))
        }
    }
}

/// PARITY: `get_cloud_provider` (upstream lines 238-253).
pub fn get_cloud_provider() -> Result<Option<CloudProvider>, String> {
    let scope = home_key();
    loop {
        let before = registry_generation();
        if let Some(cached) = cached_providers()
            .lock()
            .unwrap()
            .get(&(scope.clone(), before))
            .cloned()
        {
            return Ok(cached);
        }
        let (resolved, definitive) = resolve_provider_uncached()?;
        if registry_generation() != before {
            continue;
        }
        if definitive {
            let mut cache = cached_providers().lock().unwrap();
            cache.retain(|(h, _), _| h != &scope);
            cache.insert((scope.clone(), before), resolved.clone());
            return Ok(resolved);
        }
        return Ok(resolved);
    }
}

// ── backend predicates ───────────────────────────────────────────────────────

fn get_cdp_override_raw() -> String {
    if let Some(seam) = CDP_OVERRIDE.with(|slot| slot.borrow().clone()) {
        return seam.unwrap_or_default().trim().to_string();
    }
    std::env::var("BROWSER_CDP_URL")
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn terminal_env(name: &str, default: &str) -> String {
    if let Some(seam) = TERMINAL_ENV_OVERRIDE.with(|slot| slot.borrow().clone()) {
        return seam.unwrap_or_else(|| default.to_string());
    }
    std::env::var(name).unwrap_or_else(|_| default.to_string())
}

/// PARITY: `is_local_backend` (upstream lines 256-267).
///
/// Unknown explicit providers (`get_cloud_provider` `Err`) map to non-local
/// (fail closed: SSRF protection stays on).
pub fn is_local_backend() -> bool {
    if !get_cdp_override_raw().is_empty() {
        return false;
    }
    match get_cloud_provider() {
        Ok(Some(_)) => return false,
        Ok(None) => {}
        Err(_) => return false,
    }
    terminal_env("TERMINAL_ENV", "local")
        .trim()
        .to_lowercase()
        .as_str()
        .eq("local")
        || terminal_env("TERMINAL_ENV", "local")
            .trim()
            .to_lowercase()
            .is_empty()
}

/// PARITY: `browser_backend_name` (upstream lines 270-284).
pub fn browser_backend_name(local_engine: Option<&str>) -> Result<String, String> {
    if !get_cdp_override_raw().is_empty() {
        return Ok("cdp".to_string());
    }
    if let Some(engine) = local_engine {
        if !engine.is_empty() {
            return Ok(engine.to_string());
        }
    }
    match get_cloud_provider()? {
        Some(provider) => {
            if provider.name.is_empty() {
                Ok("other".to_string())
            } else {
                Ok(provider.name)
            }
        }
        None => {
            if get_browser_engine() == "lightpanda" {
                Ok("lightpanda".to_string())
            } else {
                Ok("local".to_string())
            }
        }
    }
}
