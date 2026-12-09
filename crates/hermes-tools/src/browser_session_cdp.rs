//! User-supplied CDP endpoints (live `/browser connect`, `BROWSER_CDP_URL`,
//! `browser.cdp_url`), dialog-policy config and the per-task CDP supervisor lifecycle.
//!
//! PARITY: `browser/session_cdp.py` @ a6d60ed (whole module, 159 lines).
//! Observable behavior is ported 1:1; unported subsystems arrive as seams
//! that fail exactly like the upstream `except` fallbacks.
//!
//! PORT SEAMS (each names the upstream import it stands in for):
//! - `hermes_constants.hermes_home_key` — unported; the profile key here is
//!   `get_hermes_home().to_string_lossy()` (the same fallback
//!   `tool_result_storage` uses until the helper lands).
//! - `agent.secret_scope` (`is_multiplex_active`, `serves_routed_profile`,
//!   `current_secret_scope`, `get_secret`) — deferred; multiplex reads as
//!   inactive and the env read is a plain `BROWSER_CDP_URL` env read (the
//!   upstream non-multiplexed path) unless a test installs a scope map or
//!   the multiplex flag. This matches the `tool_backend_helpers` seam.
//! - `browser.session_cloud.browser_cfg` — deferred; reads come from an
//!   installed config map (empty by default, i.e. upstream-absent behavior)
//!   until `session_cloud` ports.
//! - `agent.proxy_bypass.loopback_request_kwargs` — inlined: the discovery
//!   client disables the proxy only for loopback targets (same observable
//!   wire behavior: loopback skips the proxy, remote keeps env proxy).
//! - `agent.redaction.cdp_path.redact_cdp_url` — unported; log lines never
//!   carry endpoint text (RULES §8: no secrets in logs).
//! - `browser.session._active_sessions` / `_cleanup_lock` — the per-task
//!   fallback CDP URL arrives via an installed session map (empty default).
//! - `browser.supervisor.SUPERVISOR_REGISTRY` — injected registry trait
//!   object with the same `get_or_start` / `stop` surface; attach and
//!   teardown failures are swallowed exactly like the upstream
//!   `except Exception` paths. A missing registry is a silent no-op (the
//!   upstream `ImportError` path).

use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::Duration;

/// Timeout for CDP `/json/version` discovery (upstream `timeout=10`).
pub const DISCOVERY_TIMEOUT_SECS: u64 = 10;

/// PARITY: `browser.supervisor_dialogs.DEFAULT_DIALOG_POLICY` @ a6d60ed.
pub const DEFAULT_DIALOG_POLICY: &str = "must_respond";
/// PARITY: `browser.supervisor_dialogs.DEFAULT_DIALOG_TIMEOUT_S` @ a6d60ed.
pub const DEFAULT_DIALOG_TIMEOUT_S: f64 = 300.0;
/// PARITY: `browser.supervisor_dialogs._VALID_POLICIES` @ a6d60ed.
pub const VALID_DIALOG_POLICIES: [&str; 3] =
    ["must_respond", "auto_dismiss", "auto_accept"];

// ── process state (upstream `_live_overrides` / `_live_generations`) ─────────

struct LiveState {
    urls: HashMap<String, String>,
    generations: HashMap<String, u64>,
}

static LIVE: OnceLock<Mutex<LiveState>> = OnceLock::new();

fn live_state() -> &'static Mutex<LiveState> {
    LIVE.get_or_init(|| {
        Mutex::new(LiveState {
            urls: HashMap::new(),
            generations: HashMap::new(),
        })
    })
}

fn lock_live() -> std::sync::MutexGuard<'static, LiveState> {
    live_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Profile key: `hermes_home_key()` is unported, so the resolved home path
/// stands in (same fallback as `tool_result_storage`).
fn home_key() -> String {
    hermes_constants::get_hermes_home()
        .to_string_lossy()
        .into_owned()
}

// ── deferred seams (upstream monkeypatch points) ────────────────────────────

/// `agent.secret_scope.is_multiplex_active` — deferred; reads inactive
/// (upstream non-multiplexed path) unless a test flips it.
static MULTIPLEX_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Test seam: force the multiplex verdict for `live_cdp_override`.
#[doc(hidden)]
pub fn set_multiplex_active_for_test(active: bool) {
    MULTIPLEX_ACTIVE.store(active, Ordering::SeqCst);
}

/// `agent.secret_scope` routed-profile scope map — deferred; `None` (default)
/// means the plain `BROWSER_CDP_URL` env read.
static SECRET_SCOPE: OnceLock<Mutex<Option<HashMap<String, String>>>> = OnceLock::new();

fn lock_scope() -> std::sync::MutexGuard<'static, Option<HashMap<String, String>>> {
    SECRET_SCOPE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Test seam: install (`Some`) or remove (`None`) the routed secret scope
/// that `env_cdp_url` reads `BROWSER_CDP_URL` from.
#[doc(hidden)]
pub fn set_secret_scope_for_test(scope: Option<HashMap<String, String>>) {
    *lock_scope() = scope;
}

/// `browser.session_cloud` config map — deferred; empty by default (every
/// key reads as absent, the upstream `{}`-section behavior).
static BROWSER_CFG: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

fn lock_cfg() -> std::sync::MutexGuard<'static, HashMap<String, String>> {
    BROWSER_CFG
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Test seam: stand in for `browser_cfg(key, ...)` (upstream monkeypatches
/// `browser.session_cloud.browser_section`).
#[doc(hidden)]
pub fn set_browser_cfg_for_test(key: &str, value: Option<String>) {
    let mut cfg = lock_cfg();
    match value {
        Some(value) => {
            cfg.insert(key.to_string(), value);
        }
        None => {
            cfg.remove(key);
        }
    }
}

/// Test seam: drop every installed `browser_cfg` value.
#[doc(hidden)]
pub fn clear_browser_cfg_for_test() {
    lock_cfg().clear();
}

fn browser_cfg(key: &str) -> Option<String> {
    lock_cfg().get(key).cloned()
}

/// `browser.session._active_sessions` per-task `cdp_url` fallback —
/// deferred; empty by default.
static SESSION_CDP_URLS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

fn lock_sessions() -> std::sync::MutexGuard<'static, HashMap<String, String>> {
    SESSION_CDP_URLS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Test seam: stand in for `browser.session._active_sessions[task_id]`.
#[doc(hidden)]
pub fn set_session_cdp_url_for_test(task_id: &str, url: Option<&str>) {
    let mut sessions = lock_sessions();
    match url {
        Some(url) => {
            sessions.insert(task_id.to_string(), url.to_string());
        }
        None => {
            sessions.remove(task_id);
        }
    }
}

/// `browser.supervisor.SUPERVISOR_REGISTRY` surface this module needs.
pub trait CdpSupervisorRegistry: Send + Sync {
    /// PARITY: `SUPERVISOR_REGISTRY.get_or_start(...)`.
    fn get_or_start(
        &self,
        task_id: &str,
        cdp_url: &str,
        dialog_policy: &str,
        dialog_timeout_s: f64,
    );
    /// PARITY: `SUPERVISOR_REGISTRY.stop(task_id)`.
    fn stop(&self, task_id: &str);
}

static REGISTRY: OnceLock<Mutex<Option<Arc<dyn CdpSupervisorRegistry>>>> = OnceLock::new();

fn lock_registry() -> std::sync::MutexGuard<'static, Option<Arc<dyn CdpSupervisorRegistry>>> {
    REGISTRY
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Install the CDP supervisor registry (the supervisor owner wires this once
/// `browser.supervisor` ports); `None` restores the unported default.
pub fn set_cdp_supervisor_registry(registry: Option<Arc<dyn CdpSupervisorRegistry>>) {
    *lock_registry() = registry;
}

/// CDP `/json/version` discovery fetch: `Some(ws_url)` on success, `None`
/// when discovery fails (any failure falls back to the raw endpoint).
pub type DiscoveryFetch = dyn Fn(&str) -> Option<String> + Send + Sync;

static DISCOVERY_FETCH: OnceLock<Mutex<Option<Arc<DiscoveryFetch>>>> = OnceLock::new();

fn lock_discovery() -> std::sync::MutexGuard<'static, Option<Arc<DiscoveryFetch>>> {
    DISCOVERY_FETCH
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Test seam: stand in for `requests.get(version_url, timeout=10)` (upstream
/// tests patch `requests.get`; no test may hit the network).
#[doc(hidden)]
pub fn set_discovery_fetch_for_test(fetch: Option<Arc<DiscoveryFetch>>) {
    *lock_discovery() = fetch;
}

// ── URL helpers ─────────────────────────────────────────────────────────────

/// Host of a URL for the loopback check (scheme optional, userinfo and port
/// stripped, lowercased, trailing dot removed).
fn url_host(url: &str) -> String {
    let raw = url.trim();
    let after_scheme = match raw.split_once("://") {
        Some((_, rest)) => rest,
        None => raw.strip_prefix("//").unwrap_or(raw),
    };
    let authority = after_scheme.split('/').next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(bracketed) = hostport.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else if hostport.chars().filter(|c| *c == ':').count() == 1 {
        hostport.split(':').next().unwrap_or("")
    } else if hostport.contains(':') {
        // Unbracketed multi-colon host: unparseable, fail closed (not loopback).
        return hostport.to_lowercase();
    } else {
        hostport
    };
    host.trim().trim_end_matches('.').to_lowercase()
}

/// PARITY: `agent.proxy_bypass.is_loopback_host` for the discovery dial:
/// `localhost` or any loopback IP literal (`127.x.x.x`, `::1`,
/// `::ffff:127.x.x.x`).
fn is_loopback_host(host: &str) -> bool {
    let host = host
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .trim_end_matches('.')
        .to_lowercase();
    if host == "localhost" || host.starts_with("::ffff:127.") {
        // shortcut: v4-mapped loopback is one prefix check; revisit if IPv6 forms grow.
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

fn is_loopback_url(url: &str) -> bool {
    is_loopback_host(&url_host(url))
}

/// PARITY: the upstream `requests.get(version_url, timeout=10,
/// **loopback_request_kwargs(version_url))` exchange. A loopback target
/// skips the proxy (`no_proxy()` on this one-shot client); a remote target
/// keeps the ambient proxy env. Never raises: `None` means "use the raw
/// endpoint" exactly like the upstream `except` path.
fn fetch_websocket_debugger_url(version_url: &str) -> Option<String> {
    if let Some(fetch) = lock_discovery().clone() {
        return fetch(version_url);
    }
    let builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(DISCOVERY_TIMEOUT_SECS));
    let builder = if is_loopback_url(version_url) {
        builder.no_proxy()
    } else {
        builder
    };
    let client = builder.build().ok()?;
    let response = client.get(version_url).send().ok()?;
    let response = response.error_for_status().ok()?;
    let body = response.text().ok()?;
    let payload: serde_json::Value = serde_json::from_str(&body).ok()?;
    payload
        .get("webSocketDebuggerUrl")
        .and_then(|value| value.as_str())
        .map(str::to_string)
}

// ── endpoint resolution ─────────────────────────────────────────────────────

/// Normalize a CDP endpoint into a concrete websocket URL.
///
/// PARITY: `resolve_cdp_override` (upstream lines 32-52). Full
/// `ws://.../devtools/browser/...` endpoints pass through; HTTP discovery
/// roots and bare `ws://host:port` resolve via `/json/version` →
/// `webSocketDebuggerUrl` (any discovery failure falls back to the raw value).
pub fn resolve_cdp_override(cdp_url: &str) -> String {
    let raw = cdp_url.trim();
    if raw.is_empty() {
        return String::new();
    }
    if raw.to_lowercase().contains("/devtools/browser/") {
        return raw.to_string();
    }
    let lowered = raw.to_lowercase();
    let mut discovery_url = raw.to_string();
    if lowered.starts_with("ws://") || lowered.starts_with("wss://") {
        // PARITY: bare `ws://host:port` only — `raw.count(":") == 2 and
        // `rsplit(":", 1)` numeric and no `/` past the scheme split.
        let bare = raw.chars().filter(|c| *c == ':').count() == 2
            && {
                let after_last = raw
                    .trim_end_matches('/')
                    .rsplit(':')
                    .next()
                    .unwrap_or("");
                !after_last.is_empty()
                    && after_last.bytes().all(|b| b.is_ascii_digit())
            }
            && {
                let past_scheme = raw.splitn(3, ':').nth(2).unwrap_or("");
                !past_scheme.contains('/')
            };
        if !bare {
            return raw.to_string();
        }
        let rest = raw.splitn(2, "://").nth(1).unwrap_or("");
        let scheme = if lowered.starts_with("ws://") {
            "http://"
        } else {
            "https://"
        };
        discovery_url = format!("{scheme}{rest}");
    }
    let version_url = if discovery_url.to_lowercase().ends_with("/json/version") {
        discovery_url
    } else {
        format!("{}/json/version", discovery_url.trim_end_matches('/'))
    };
    match fetch_websocket_debugger_url(&version_url) {
        Some(ws_url) if !ws_url.trim().is_empty() => ws_url.trim().to_string(),
        _ => {
            // Endpoint text is never logged (RULES §8); upstream logs it redacted.
            log::debug!("CDP discovery fell back to the raw endpoint");
            raw.to_string()
        }
    }
}

/// The current profile's live `/browser connect` endpoint, or "".
///
/// PARITY: `live_cdp_override` (upstream lines 55-60). On a multiplexed
/// gateway a context with no profile bound answers "" rather than the launch
/// profile's endpoint (the fail-closed `get_secret` parallel).
pub fn live_cdp_override() -> String {
    if hermes_constants::get_hermes_home_override().is_none()
        && MULTIPLEX_ACTIVE.load(Ordering::SeqCst)
    {
        return String::new();
    }
    lock_live()
        .urls
        .get(&home_key())
        .cloned()
        .unwrap_or_default()
}

/// Set (or with a falsy `url` clear) the current profile's live endpoint and
/// bump its generation.
///
/// PARITY: `set_live_cdp_override` (upstream lines 63-70).
pub fn set_live_cdp_override(url: Option<&str>) {
    let key = home_key();
    let mut state = lock_live();
    match url {
        Some(url) if !url.is_empty() => {
            state.urls.insert(key.clone(), url.to_string());
        }
        _ => {
            state.urls.remove(&key);
        }
    }
    *state.generations.entry(key).or_insert(0) += 1;
}

/// The current (or `home_key`'s) profile's live-endpoint generation.
///
/// PARITY: `live_cdp_generation` (upstream lines 73-77).
pub fn live_cdp_generation(home_key: Option<&str>) -> u64 {
    let key = home_key.map(str::to_string).unwrap_or_else(self::home_key);
    lock_live().generations.get(&key).copied().unwrap_or(0)
}

/// `BROWSER_CDP_URL` from this profile's secret scope. A routed profile reads
/// only its own `.env` (`os.environ` holds the launch profile's value).
///
/// PARITY: `env_cdp_url` (upstream lines 80-87). The routed branch reads the
/// installed scope map; the default branch is the plain env read (the
/// upstream non-multiplexed path).
pub fn env_cdp_url() -> String {
    if let Some(scope) = lock_scope().clone() {
        return scope
            .get("BROWSER_CDP_URL")
            .cloned()
            .unwrap_or_default()
            .trim()
            .to_string();
    }
    std::env::var("BROWSER_CDP_URL")
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// The *configured* CDP override, no network I/O: live `/browser connect` >
/// `BROWSER_CDP_URL` > `browser.cdp_url`. Is-it-configured gates (check_fns,
/// local-mode checks, doctor) MUST use this: a 10 s discovery probe against
/// a stale URL would stall every schema build.
///
/// PARITY: `get_cdp_override_raw` (upstream lines 90-94).
pub fn get_cdp_override_raw() -> String {
    let live = live_cdp_override();
    if !live.is_empty() {
        return live;
    }
    let env = env_cdp_url();
    if !env.is_empty() {
        return env;
    }
    browser_cfg("cdp_url")
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

/// Resolved CDP override URL, or "". May do HTTP discovery: call only on
/// paths about to connect.
///
/// PARITY: `get_cdp_override` (upstream lines 97-100).
pub fn get_cdp_override() -> String {
    let raw = get_cdp_override_raw();
    if raw.is_empty() {
        String::new()
    } else {
        resolve_cdp_override(&raw)
    }
}

/// `browser.dialog_policy` + `browser.dialog_timeout_s`; supervisor defaults
/// when absent/invalid.
///
/// PARITY: `get_dialog_policy_config` (upstream lines 103-115).
pub fn get_dialog_policy_config() -> (String, f64) {
    let policy = browser_cfg("dialog_policy")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_DIALOG_POLICY.to_string());
    let policy = if VALID_DIALOG_POLICIES.contains(&policy.as_str()) {
        policy
    } else {
        log::debug!("invalid browser.dialog_policy; using default");
        DEFAULT_DIALOG_POLICY.to_string()
    };
    let timeout_s = browser_cfg("dialog_timeout_s")
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|timeout_s| *timeout_s > 0.0)
        .unwrap_or(DEFAULT_DIALOG_TIMEOUT_S);
    (policy, timeout_s)
}

/// Start the CDP supervisor for `task_id` when an endpoint is reachable
/// (idempotent; restarts on a URL change). URL precedence: the CDP override,
/// then the session's own `cdp_url`. A failed attach never breaks the session.
///
/// PARITY: `ensure_cdp_supervisor` (upstream lines 118-137).
pub fn ensure_cdp_supervisor(task_id: &str) {
    let mut cdp_url = get_cdp_override();
    if cdp_url.is_empty() {
        let session_cdp_url = lock_sessions().get(task_id).cloned().unwrap_or_default();
        if session_cdp_url.trim().is_empty() {
            return;
        }
        cdp_url = resolve_cdp_override(&session_cdp_url);
    }
    if cdp_url.is_empty() {
        return;
    }
    let Some(registry) = lock_registry().clone() else {
        return;
    };
    let (policy, timeout_s) = get_dialog_policy_config();
    let attached = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        registry.get_or_start(task_id, &cdp_url, &policy, timeout_s);
    }));
    if attached.is_err() {
        log::debug!("CDP supervisor attach failed (non-fatal)");
    }
}

/// Stop `task_id`'s CDP supervisor if one exists.
///
/// PARITY: `stop_cdp_supervisor` (upstream lines 140-146). Teardown never
/// aborts on a supervisor error.
pub fn stop_cdp_supervisor(task_id: &str) {
    let Some(registry) = lock_registry().clone() else {
        return;
    };
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        registry.stop(task_id);
    }));
    if stopped.is_err() {
        log::debug!("CDP supervisor stop failed (non-fatal)");
    }
}
