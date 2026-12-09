//! Browser Provider ABC: pluggable cloud browser backends (Browserbase,
//! Browser Use, Firecrawl, …).
//!
//! PARITY: `agent/browser_provider.py` @ a6d60ed (whole module, lines 1-57).
//! Providers register via `PluginContext.register_browser_provider`; the
//! active one (selected by `browser.cloud_provider`) supplies the CDP browser
//! `browser_exec` drives in cloud mode. They live in `<repo>/plugins/browser/<name>/`
//! (built-in) or `~/.hermes/plugins/browser/<name>/` (user).
//!
//! Session metadata contract (legacy `CloudBrowserProvider` shape;
//! `browser.session` caches it as-is). `bb_session_id` is a legacy key name
//! kept verbatim — it holds the provider's session ID regardless of provider:
//!
//! - `session_name`: str — unique session label (logs only)
//! - `bb_session_id`: str — provider session ID (for close/cleanup)
//! - `cdp_url`: str — CDP websocket URL
//! - `expires_at`: str — optional provider-authoritative ISO timestamp
//! - `features`: dict — feature flags that were enabled
//! - `external_call_id`: str — optional, managed-gateway billing key

use serde_json::Value;

/// Abstract base for a cloud browser backend.
///
/// PARITY: `BrowserProvider` (upstream lines 21-57). `get_setup_schema` may
/// add `"post_setup"` naming a `hermes tools` install hook (the schema
/// default is `ProviderBase`'s row).
pub trait BrowserCloudProvider: Send + Sync {
    /// The `browser.cloud_provider` value (ProviderBase's `name`).
    fn name(&self) -> &str;

    /// True when this provider can service calls. Cheap check only (env var,
    /// token readable, dep importable) — must NOT make network calls; runs at
    /// tool-registration time and on every `hermes tools` paint.
    fn is_available(&self) -> bool;

    /// Create a cloud browser session and return the metadata dict from the
    /// module docs. `Err` carries what upstream raises: `ValueError` (missing
    /// credentials) or `RuntimeError` (network / API failure); the dispatcher
    /// surfaces these to the user.
    fn create_session(&self, task_id: &str) -> Result<Value, String>;

    /// Release a cloud session by provider session ID. Returns true on
    /// success, false on failure; never raises (log and return false so the
    /// dispatcher's cleanup loop keeps moving).
    fn close_session(&self, session_id: &str) -> bool;

    /// Best-effort teardown from atexit / signal handlers. Must tolerate
    /// missing credentials and network errors; must not raise.
    fn emergency_cleanup(&self, session_id: &str);
}
