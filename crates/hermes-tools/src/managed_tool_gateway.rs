//! Generic managed-tool gateway helpers for Nous-hosted vendor passthroughs.
//!
//! PARITY: tools/managed_tool_gateway.py @ a6d60ed (whole module, 183 LOC,
//! ported 1:1 for the observable surfaces).
//!
//! Deferred seams (each fails like the upstream `except Exception` path, never
//! with fake success):
//! - `hermes_cli.auth` (`get_provider_auth_state`, `resolve_nous_access_token`)
//!   — unported CLI crate. Provider state is read from the real `auth.json`
//!   files (profile then global-root fallback, same shadowing as upstream);
//!   the network refresh is a [`ResolveHook`] that defaults to a failed
//!   refresh (falls back to the cached token, the upstream `except Exception`
//!   path). Tests install a hook standing in for
//!   `monkeypatch.setattr("hermes_cli.auth.resolve_nous_access_token", ...)`.
//! - `hermes_cli.anon_auth` (`guest_allowed`, `is_guest_state`,
//!   `held_connectors_token`, `ensure_portal_identity`, `clear_dead_guest`,
//!   `AnonCredentialDead`) — unported. `is_guest_state` (`auth_method ==
//!   "anonymous"`) and `held_connectors_token` (expiry-aware slot pick) are
//!   implemented in full; `guest_allowed` defaults to `true` (the upstream
//!   value when the `nous` config section is absent) with a test override
//!   standing in for the config read; dead-credential replacement degrades to
//!   `None` (retired, never silently replaced) until the hooks land.
//! - `agent.secret_scope` (`get_secret`, `UnscopedSecretError`) — unported
//!   agent crate. The override degrades to a plain `TOOL_GATEWAY_USER_TOKEN`
//!   env read, which is the upstream behavior outside a multiplexed turn.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

const DEFAULT_TOOL_GATEWAY_DOMAIN: &str = "nousresearch.com";
const DEFAULT_TOOL_GATEWAY_SCHEME: &str = "https";
const NOUS_ACCESS_TOKEN_REFRESH_SKEW_SECONDS: i64 = 120;

const ANON_AUTH_METHOD: &str = "anonymous";
const ANON_ACCOUNT_LOCKED: &str = "anon_account_locked";

/// Resolved shared managed-tool gateway config for one vendor.
///
/// PARITY: `ManagedToolGatewayConfig` dataclass (upstream lines 21-26).
/// `managed_mode` is always `true` when constructed via `_vendor_gateway`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedToolGatewayConfig {
    pub vendor: String,
    pub gateway_origin: String,
    pub nous_user_token: String,
    pub managed_mode: bool,
}

/// Upstream `ValueError("TOOL_GATEWAY_SCHEME must be 'http' or 'https'")`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ToolGatewaySchemeError {
    #[error("TOOL_GATEWAY_SCHEME must be 'http' or 'https'")]
    InvalidScheme,
}

/// Upstream `resolve_nous_access_token` failure shape.
///
/// `Dead(code)` mirrors `AnonCredentialDead` (carries `code`);
/// `Other(message)` mirrors any other `Exception`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    Dead(String),
    Other(String),
}

/// Test seam for `hermes_cli.auth.resolve_nous_access_token`.
///
/// Takes the refresh skew seconds, returns the refreshed token or the
/// failure shape upstream would raise.
pub type ResolveHook = dyn Fn(i64) -> Result<String, ResolveError> + Send + Sync;
/// Test seam for `hermes_cli.anon_auth.clear_dead_guest`.
pub type ClearDeadHook = dyn Fn(&str, Option<&str>) + Send + Sync;
/// Test seam for `hermes_cli.anon_auth.ensure_portal_identity`.
/// `true` means an identity exists (non-`None` return upstream).
pub type EnsurePortalHook = dyn Fn() -> bool + Send + Sync;

/// Injected `gateway_builder`: `vendor -> gateway_origin`.
pub type GatewayBuilder = dyn Fn(&str) -> Result<String, ToolGatewaySchemeError> + Send + Sync;
/// Injected `token_reader`: `() -> token or None`.
pub type TokenReader = dyn Fn() -> Option<String> + Send + Sync;

static RESOLVE_HOOK: OnceLock<Mutex<Option<Arc<ResolveHook>>>> = OnceLock::new();
static CLEAR_DEAD_HOOK: OnceLock<Mutex<Option<Arc<ClearDeadHook>>>> = OnceLock::new();
static ENSURE_PORTAL_HOOK: OnceLock<Mutex<Option<Arc<EnsurePortalHook>>>> = OnceLock::new();

fn resolve_hook() -> Option<Arc<ResolveHook>> {
    RESOLVE_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
}

fn clear_dead_hook() -> Option<Arc<ClearDeadHook>> {
    CLEAR_DEAD_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
}

fn ensure_portal_hook() -> Option<Arc<EnsurePortalHook>> {
    ENSURE_PORTAL_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
}

/// Install (or clear with `None`) the refresh hook. Test seam.
pub fn set_resolve_hook_for_test(hook: Option<Arc<ResolveHook>>) {
    let cell = RESOLVE_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = hook;
}

/// Install (or clear with `None`) the dead-guest clear hook. Test seam.
pub fn set_clear_dead_hook_for_test(hook: Option<Arc<ClearDeadHook>>) {
    let cell = CLEAR_DEAD_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = hook;
}

/// Install (or clear with `None`) the portal-identity hook. Test seam.
pub fn set_ensure_portal_hook_for_test(hook: Option<Arc<EnsurePortalHook>>) {
    let cell = ENSURE_PORTAL_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = hook;
}

std::thread_local! {
    static GUEST_ALLOWED_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static PROVIDER_STATE_OVERRIDE: std::cell::RefCell<Option<Option<Value>>> =
        const { std::cell::RefCell::new(None) };
}

/// Test seam: force `guest_allowed()` (stands in for the `nous.guest`
/// config read). `None` clears the override.
#[doc(hidden)]
pub fn set_guest_allowed_for_test(value: Option<bool>) {
    GUEST_ALLOWED_OVERRIDE.with(|slot| slot.set(value));
}

/// Test seam: force `_read_nous_provider_state()`.
/// `None` clears (real files); `Some(None)` forces `None`;
/// `Some(Some(state))` forces that state.
#[doc(hidden)]
pub fn set_provider_state_for_test(value: Option<Option<Value>>) {
    PROVIDER_STATE_OVERRIDE.with(|slot| *slot.borrow_mut() = value);
}

fn clean_opt(value: Option<&str>) -> Option<String> {
    let text = value?.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

/// Return the Hermes auth store path, honoring `HERMES_HOME` overrides.
///
/// PARITY: `auth_json_path` (upstream lines 35-36).
pub fn auth_json_path() -> PathBuf {
    hermes_constants::get_hermes_home().join("auth.json")
}

/// True when the state is a free-tier (`anonymous`) identity.
///
/// PARITY: `hermes_cli.anon_auth.is_guest_state` (`auth_method == "anonymous"`).
pub fn is_guest_state(state: &Value) -> bool {
    state
        .as_object()
        .and_then(|m| m.get("auth_method"))
        .and_then(|v| v.as_str())
        == Some(ANON_AUTH_METHOD)
}

/// Whether guests are allowed (`nous.guest`, default true).
///
/// Deferred seam: the CLI config crate is unported, so this returns the
/// upstream default-when-absent (`true`); tests override it. The upstream
/// unreadable-config fail-closed (`false`) lands with the config port.
pub fn guest_allowed() -> bool {
    if let Some(v) = GUEST_ALLOWED_OVERRIDE.with(|slot| slot.get()) {
        return v;
    }
    true
}

fn read_provider_state_from_file(path: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    let store: Value = serde_json::from_str(&raw).ok()?;
    let state = store.get("providers")?.get("nous")?;
    if state.is_object() {
        Some(state.clone())
    } else {
        None
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    if let (Ok(a), Ok(b)) = (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        return a == b;
    }
    left == right
}

/// The profile's Nous state, or `None`.
///
/// A free-tier identity counts only while guests are allowed. Resolves
/// through the same profile-then-global-root fallback every other credential
/// reader uses.
///
/// PARITY: `_read_nous_provider_state` (upstream lines 39-60). Any I/O or
/// parse failure returns `None` (the upstream `except Exception` path).
pub fn read_nous_provider_state() -> Option<Value> {
    if let Some(forced) = PROVIDER_STATE_OVERRIDE.with(|slot| slot.borrow().clone()) {
        return match forced {
            None => None,
            Some(state) => {
                if is_guest_state(&state) && !guest_allowed() {
                    None
                } else {
                    Some(state)
                }
            }
        };
    }
    let profile_path = auth_json_path();
    if let Some(state) = read_provider_state_from_file(&profile_path) {
        if is_guest_state(&state) && !guest_allowed() {
            return None;
        }
        return Some(state);
    }
    let global_path = hermes_constants::get_default_hermes_root().join("auth.json");
    if same_path(&global_path, &profile_path) {
        return None;
    }
    match read_provider_state_from_file(&global_path) {
        Some(state) => {
            if is_guest_state(&state) && !guest_allowed() {
                None
            } else {
                Some(state)
            }
        }
        None => None,
    }
}

fn parse_iso_timestamp(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let normalized = if text.ends_with('Z') {
        format!("{}+00:00", &text[..text.len() - 1])
    } else {
        text.to_string()
    };
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&normalized) {
        return Some(dt.timestamp() as f64 + f64::from(dt.timestamp_subsec_nanos()) / 1e9);
    }
    for fmt in &["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M:%S%.f"] {
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(&normalized, fmt) {
            return Some(naive.and_utc().timestamp() as f64);
        }
    }
    None
}

fn is_expiring(expires_at: Option<&Value>, skew_seconds: i64) -> bool {
    let text = expires_at.and_then(|v| v.as_str()).unwrap_or("");
    let Some(epoch) = parse_iso_timestamp(text) else {
        return true;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    epoch <= now + skew_seconds as f64
}

/// The bearer a connectors / managed-tools call sends.
///
/// Prefers a token outliving `skew_seconds`; with `skew_seconds == None`
/// an expiring-but-held token still counts (availability probes).
///
/// PARITY: `hermes_cli.anon_auth.held_connectors_token` for the shapes this
/// module uses (`access_token` + optional `expires_at`, plus a guest
/// `connectors_token` sub-slot).
pub fn held_connectors_token(state: &Value, skew_seconds: Option<i64>) -> Option<String> {
    if !state.is_object() {
        return None;
    }
    let mut slots: Vec<&Value> = vec![state];
    if is_guest_state(state) {
        if let Some(sub) = state.get("connectors_token") {
            if sub.is_object() {
                slots.push(sub);
            }
        }
    }
    let mut held: Vec<(String, Option<Value>)> = Vec::new();
    for slot in slots {
        let token = slot
            .get("access_token")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if token.is_empty() {
            continue;
        }
        held.push((token.to_string(), slot.get("expires_at").cloned()));
    }
    if held.is_empty() {
        return None;
    }
    let skew = skew_seconds.unwrap_or(0);
    for (token, expires_at) in &held {
        if !is_expiring(expires_at.as_ref(), skew) {
            return Some(token.clone());
        }
    }
    if skew_seconds.is_none() {
        return Some(held[0].0.clone());
    }
    None
}

/// Read the `TOOL_GATEWAY_USER_TOKEN` override through the secret scope.
///
/// Deferred seam: `agent.secret_scope` is unported, so this is a plain env
/// read (the upstream behavior outside multiplexing). Any
/// non-`UnscopedSecretError` failure would propagate upstream; here there is
/// no such failure mode.
///
/// PARITY: `_read_user_token_override` (upstream lines 63-74).
pub fn read_user_token_override() -> Option<String> {
    clean_opt(std::env::var("TOOL_GATEWAY_USER_TOKEN").ok().as_deref())
}

/// Cheap token probe: env override or cached auth-store token, no expiry
/// check and no network.
///
/// PARITY: `peek_nous_access_token` (upstream lines 77-82).
pub fn peek_nous_access_token() -> Option<String> {
    if let Some(explicit) = read_user_token_override() {
        return Some(explicit);
    }
    let state = read_nous_provider_state()?;
    held_connectors_token(&state, None)
}

/// Read a Nous Subscriber OAuth access token from auth store or env override.
///
/// PARITY: `read_nous_access_token` (upstream lines 85-116). A retired
/// free-tier credential is replaced once (the dead-credential rule shared
/// with inference); any other refresh failure falls back to the cached
/// token.
pub fn read_nous_access_token() -> Option<String> {
    if let Some(explicit) = read_user_token_override() {
        return Some(explicit);
    }
    let provider = read_nous_provider_state()?;
    if provider
        .as_object()
        .map(|m| m.is_empty())
        .unwrap_or(true)
    {
        return None;
    }
    if let Some(fresh) =
        held_connectors_token(&provider, Some(NOUS_ACCESS_TOKEN_REFRESH_SKEW_SECONDS))
    {
        return Some(fresh);
    }
    let cached = peek_nous_access_token();
    match resolve_hook() {
        None => cached,
        Some(hook) => match hook(NOUS_ACCESS_TOKEN_REFRESH_SKEW_SECONDS) {
            Ok(token) => Some(token),
            Err(ResolveError::Dead(code)) => replace_dead_guest_token(&provider, &code),
            Err(ResolveError::Other(message)) => {
                log::debug!("Nous access token refresh failed: {message}");
                cached
            }
        },
    }
}

fn replace_dead_guest_token(dead_state: &Value, code: &str) -> Option<String> {
    let dead_token = dead_state
        .get("anon_token")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    if let Some(hook) = clear_dead_hook() {
        hook(code, dead_token.as_deref());
    }
    if code == ANON_ACCOUNT_LOCKED {
        return None;
    }
    let ensured = match ensure_portal_hook() {
        Some(hook) => hook(),
        None => false,
    };
    if !ensured {
        return None;
    }
    match resolve_hook() {
        None => None,
        Some(hook) => match hook(NOUS_ACCESS_TOKEN_REFRESH_SKEW_SECONDS) {
            Ok(token) => clean_opt(Some(token.as_str())),
            Err(_) => {
                log::debug!("Nous free tier replacement after a retired credential failed");
                None
            }
        },
    }
}

/// Return configured shared gateway URL scheme.
///
/// PARITY: `get_tool_gateway_scheme` (upstream lines 136-141).
pub fn get_tool_gateway_scheme() -> Result<String, ToolGatewaySchemeError> {
    let scheme = std::env::var("TOOL_GATEWAY_SCHEME")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let scheme = if scheme.is_empty() {
        DEFAULT_TOOL_GATEWAY_SCHEME.to_string()
    } else {
        scheme
    };
    if scheme == "http" || scheme == "https" {
        Ok(scheme)
    } else {
        Err(ToolGatewaySchemeError::InvalidScheme)
    }
}

fn strip_slashes(value: &str) -> &str {
    value.trim().trim_matches('/')
}

/// Return the gateway origin for a specific vendor.
///
/// PARITY: `build_vendor_gateway_url` (upstream lines 144-149).
pub fn build_vendor_gateway_url(vendor: &str) -> Result<String, ToolGatewaySchemeError> {
    let override_name = format!("{}_GATEWAY_URL", vendor.to_uppercase().replace('-', "_"));
    let explicit = std::env::var(&override_name)
        .unwrap_or_default()
        .trim()
        .trim_end_matches('/')
        .to_string();
    if !explicit.is_empty() {
        return Ok(explicit);
    }
    let shared_domain = std::env::var("TOOL_GATEWAY_DOMAIN")
        .unwrap_or_default();
    let shared_domain = strip_slashes(&shared_domain);
    let shared_domain = if shared_domain.is_empty() {
        DEFAULT_TOOL_GATEWAY_DOMAIN
    } else {
        shared_domain
    };
    Ok(format!(
        "{}://{vendor}-gateway.{shared_domain}",
        get_tool_gateway_scheme()?
    ))
}

fn vendor_gateway(
    vendor: &str,
    gateway_builder: Option<&GatewayBuilder>,
    token_reader: Option<&TokenReader>,
) -> Result<Option<ManagedToolGatewayConfig>, ToolGatewaySchemeError> {
    let gateway_origin = match gateway_builder {
        Some(build) => build(vendor)?,
        None => build_vendor_gateway_url(vendor)?,
    };
    let nous_user_token = match token_reader {
        Some(read) => read(),
        None => read_nous_access_token(),
    };
    let (Some(origin), Some(token)) = (Some(gateway_origin), nous_user_token) else {
        return Ok(None);
    };
    if origin.is_empty() || token.is_empty() {
        return Ok(None);
    }
    Ok(Some(ManagedToolGatewayConfig {
        vendor: vendor.to_string(),
        gateway_origin: origin,
        nous_user_token: token,
        managed_mode: true,
    }))
}

/// Resolve shared managed-tool gateway config for a vendor (entitled only).
///
/// PARITY: `resolve_managed_tool_gateway` (upstream lines 160-166).
pub fn resolve_managed_tool_gateway(
    vendor: &str,
    gateway_builder: Option<&GatewayBuilder>,
    token_reader: Option<&TokenReader>,
) -> Result<Option<ManagedToolGatewayConfig>, ToolGatewaySchemeError> {
    if !crate::tool_backend_helpers::managed_nous_tools_enabled(false) {
        return Ok(None);
    }
    vendor_gateway(vendor, gateway_builder, token_reader)
}

/// Perplexity `search_type: "fast"` needs a usable token, not entitlement.
///
/// PARITY: `resolve_free_search_gateway` (upstream lines 169-174).
pub fn resolve_free_search_gateway(
    token_reader: Option<&TokenReader>,
) -> Result<Option<ManagedToolGatewayConfig>, ToolGatewaySchemeError> {
    vendor_gateway("perplexity", None, token_reader)
}

/// True when a gateway URL and a likely-usable token are present.
///
/// Defaults to [`peek_nous_access_token`] (no OAuth refresh); callers about
/// to make a real request use [`resolve_managed_tool_gateway`] instead.
///
/// PARITY: `is_managed_tool_gateway_ready` (upstream lines 177-183).
pub fn is_managed_tool_gateway_ready(
    vendor: &str,
    gateway_builder: Option<&GatewayBuilder>,
    token_reader: Option<&TokenReader>,
) -> Result<bool, ToolGatewaySchemeError> {
    if let Some(reader) = token_reader {
        return Ok(resolve_managed_tool_gateway(vendor, gateway_builder, Some(reader))?.is_some());
    }
    let peek = || peek_nous_access_token();
    Ok(resolve_managed_tool_gateway(vendor, gateway_builder, Some(&peek))?.is_some())
}
