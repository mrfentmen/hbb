//! Browser page backends registered by plugins, consumed by the browser vault.
//!
//! PARITY: `agent/browser_page_registry.py` @ a6d60ed (whole module, 29 LOC).
//! Upstream builds one ProviderRegistry[BrowserPageBackend] and exports its bound
//! methods; the portable surface is registration, [`backend_for_task`] and the
//! test reset.
//!
//! Divergences:
//! - Probe failures are `Err` from [`BrowserPageBackend::has_page`] rather than
//!   Python exceptions; they are debug-logged and skipped, never propagated.
//! - Backends are tried in registration order so the first registered match wins.
//!   Upstream's generic registry sorts its list by name; no caller here depends
//!   on that ordering.
//! - Scoped registrations and plugin snapshot/restore belong to the upstream
//!   generic engine and have no Rust caller; only the global map is ported.
//! - `None` is the CDP-fallback signal; the vault caller owns the CDP supervisor.
//! - Upstream raises on an empty provider name; here it is logged and ignored
//!   so a malformed plugin cannot take down the host.

use std::sync::{Arc, Mutex, OnceLock};

/// A plugin browser whose live page the vault can evaluate scripts on.
///
/// `evaluate` belongs to the separate `agent.browser_page_backend` row;
/// this registry only needs the cheap, side-effect-free page probe.
pub trait BrowserPageBackend: Send + Sync {
    /// Provider name, used for registration identity and probe logging.
    fn name(&self) -> &str;

    /// True when this backend already holds a live page for `task_id`.
    /// `Err` is a failed probe: it means "no page here", not a fatal error.
    fn has_page(&self, task_id: &str) -> Result<bool, String>;

    /// Evaluate `expression` on the task's current page and return its value;
    /// raise on failure.
    ///
    /// PARITY: `agent/browser_page_backend.py` @ a6d60ed lines 31-42 (the
    /// ABC's second abstract method). Never open a tab. With `secret=true`
    /// the expression embeds a credential: send it only over a transport
    /// that keeps it out of argv and off the network in clear text (loopback
    /// or HTTPS), never follow a redirect with it, and never log it.
    /// Exception text on that path is discarded by core. Return the
    /// expression's own value: do not resolve it as a promise or thenable —
    /// every vault script answers synchronously with a null-prototype
    /// object, and a non-null-prototype value it awaited would be resolved
    /// through the page's `Object.prototype.then`, i.e. answered by the
    /// page.
    ///
    /// The default is fail-closed (`Err`): a backend that does not carry
    /// this row's contract must not pretend to evaluate. Core wraps every
    /// secret-bearing script so a page exception never reaches the backend's
    /// error text and registers the filled value with the browser-result
    /// redaction boundary — the backend only carries the script to its page.
    fn evaluate(
        &self,
        _task_id: &str,
        _expression: &str,
        _secret: bool,
    ) -> Result<serde_json::Value, String> {
        Err(format!(
            "browser page backend '{}' does not implement evaluate",
            self.name()
        ))
    }
}

#[derive(Default)]
struct RegistryState {
    backends: Vec<Arc<dyn BrowserPageBackend>>,
}

static REGISTRY: OnceLock<Mutex<RegistryState>> = OnceLock::new();

fn registry() -> &'static Mutex<RegistryState> {
    REGISTRY.get_or_init(|| Mutex::new(RegistryState::default()))
}

/// Register a backend; same-name registration replaces the slot in place.
pub fn register_provider(backend: Arc<dyn BrowserPageBackend>) {
    let name = backend.name().trim().to_owned();
    if name.is_empty() {
        log::debug!("Browser page backend provider .name must be a non-empty string");
        return;
    }
    let mut state = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = state
        .backends
        .iter_mut()
        .find(|b| b.name().trim() == name.as_str())
    {
        log::debug!("Browser page backend provider '{name}' re-registered");
        *slot = backend;
    } else {
        log::debug!("Registered browser page backend provider '{name}'");
        state.backends.push(backend);
    }
}

/// Registered backends in registration order.
pub fn list_providers() -> Vec<Arc<dyn BrowserPageBackend>> {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .backends
        .clone()
}

/// The registered backend holding `task_id`'s live page, or `None` so the
/// vault falls back to its CDP supervisor.
pub fn backend_for_task(task_id: &str) -> Option<Arc<dyn BrowserPageBackend>> {
    for backend in list_providers() {
        match backend.has_page(task_id) {
            Ok(true) => return Some(backend),
            Ok(false) => {}
            Err(err) => log::debug!(
                "browser page backend {}.has_page raised {}",
                backend.name(),
                err
            ),
        }
    }
    None
}

/// Clear every registration. Test-only.
pub fn reset_for_tests() {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .backends
        .clear();
}
