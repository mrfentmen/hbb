//! Vault fill/one-time-code context helpers for the browser vault tool.
//!
//! PARITY: `tools/browser_vault_context.py` @ a6d60ed (whole module, 71 LOC).
//!
//! Order, for every backend: the item's metadata is read and the page origin
//! checked against it (`_bound_page_origin` in `browser_vault_tool.py`,
//! PENDING) BEFORE the backend's `fill_context` is entered, so a page on the
//! wrong origin never opens a backend's manager session or lock. Inside the
//! context a backend with its own `fill_context` has the item re-read, so the
//! origins checked and the secret resolved come from one snapshot.
//!
//! A plugin backend's failure arrives as [`PluginBackendError`] (fixed text,
//! see `agent/vault_backends/plugin.py`, PENDING) and becomes a typed refusal;
//! built-in backends behave as before.
//!
//! PORT SEAMS: upstream `LoginBackend` (`agent/vault_backends/base.py`,
//! PENDING) provides `fill_context` (default: no-op), `get_meta`, and
//! `resolve_otp`. The Rust port injects the same surface as the
//! [`VaultBackend`] trait: `has_own_fill_context` answers the
//! `type(backend).fill_context is LoginBackend.fill_context` check,
//! `enter_fill_context` answers the `with backend.fill_context()` enter, and
//! `get_meta` / `resolve_otp` answer the metadata and code reads. Upstream's
//! `plugin_errors_as_refusal` decorator becomes [`guard_plugin_errors`]
//! (Rust has no decorator that can intercept an arbitrary raise; callers wrap
//! the fallible step and the refusal JSON is identical).
//!
//! DIVERGENCES: context exit is infallible in Rust (RAII has no `__exit`
//! error); only enter can fail with [`PluginBackendError`], and it is
//! swallowed exactly as upstream swallows a context open/close failure. A
//! backend that cannot produce a code returns `None` from `resolve_otp`
//! (upstream catches every resolve exception to the same `None`).
//!
//! SECURITY: one-time codes are owned `String`s passed straight to the
//! `write` callback and never logged, formatted into errors, or stored.

use serde_json::{json, Value};

/// Fixed-text failure of a plugin login backend.
///
/// Upstream replaces the plugin's own error text (which may hold a
/// credential) with fixed text and raises outside the `except` block, so no
/// secret reaches a tool result, log line, or exception chain. The message
/// carried here is already fixed text (`"The {name} login backend failed."`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginBackendError {
    message: String,
}

impl PluginBackendError {
    /// Build the fixed-text error for the named plugin backend.
    pub fn for_backend(name: &str) -> Self {
        Self {
            message: format!("The {name} login backend failed."),
        }
    }

    /// The fixed-text message (never plugin-supplied text).
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for PluginBackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PluginBackendError {}

/// Metadata-only view of a vault item. Never contains secret values.
///
/// PARITY: the `VaultItemMeta` fields this module reads (`kind`, `origin`,
/// `allowed_origins`; `id` for identity). The full store record
/// (`agent/vault_store.py`, PENDING) carries label, timestamps, and
/// identifier fields this module never touches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultItemMeta {
    /// Opaque handle (`vault_…`, `op:…`, `bw:…`, `<plugin>:…`).
    pub id: String,
    /// Item kind (`login`, `payment`, `address`).
    pub kind: String,
    /// Primary bound origin, if any.
    pub origin: Option<String>,
    /// Every origin a manager bound to this item. Fill matching stays
    /// exact-origin against this list — no wildcard or subdomain inference.
    pub allowed_origins: Vec<String>,
}

/// The `LoginBackend` surface this module needs.
///
/// `has_own_fill_context` is false for the base no-op context (built-in
/// managers whose metadata read is a full listing and whose default context
/// freezes nothing); true for backends with their own lock/snapshot session
/// (plugin backends, external managers).
pub trait VaultBackend {
    /// True when the backend defines its own `fill_context`.
    fn has_own_fill_context(&self) -> bool {
        false
    }

    /// Metadata read. `None` when nothing is saved under `handle`.
    fn get_meta(&self, handle: &str) -> Option<VaultItemMeta>;

    /// Current one-time code, or `None` when the backend has no code for
    /// `handle` (no seed stored) or failed to mint one: the caller asks the
    /// user instead. Internal backend errors map to `None` here, never to a
    /// leaked error string.
    fn resolve_otp(&self, handle: &str) -> Option<String>;

    /// Enter the backend's `fill_context`. Only a plugin backend's context
    /// can fail to open; a code already written stands regardless.
    fn enter_fill_context(&self) -> Result<(), PluginBackendError> {
        Ok(())
    }
}

/// The refusal for a plugin failure anywhere in a fill step.
///
/// PARITY: `plugin_errors_as_refusal` (upstream lines 16-27).
pub fn plugin_error_refusal(err: &PluginBackendError) -> Value {
    json!({"success": false, "error_type": "backend_unavailable", "error": err.message()})
}

/// Run a fill step, mapping a [`PluginBackendError`] to the
/// `backend_unavailable` refusal JSON.
///
/// PARITY: `plugin_errors_as_refusal` (upstream lines 16-27). `Ok` values
/// pass through untouched; only the fixed-text error is rendered.
pub fn guard_plugin_errors(
    operation: impl FnOnce() -> Result<String, PluginBackendError>,
) -> String {
    match operation() {
        Ok(ok) => ok,
        Err(err) => plugin_error_refusal(&err).to_string(),
    }
}

/// The exact origins a vault item may be filled on (several for manager items).
///
/// PARITY: `saved_origins` (upstream lines 30-32).
pub fn saved_origins(meta: &VaultItemMeta) -> Vec<String> {
    if meta.allowed_origins.is_empty() {
        meta.origin.clone().into_iter().collect()
    } else {
        meta.allowed_origins.clone()
    }
}

/// Inside `fill_context`: `None` when the item still binds `page_origin`,
/// else the refusal.
///
/// PARITY: `snapshot_refusal` (upstream lines 35-48). Only a backend with its
/// own context is re-read; when the fresh read is gone, changed kind, or no
/// longer binds the page origin, the fill stops before anything is resolved
/// or written.
pub fn snapshot_refusal<B: VaultBackend>(
    backend: &B,
    handle: &str,
    meta: &VaultItemMeta,
    page_origin: &str,
) -> Option<Value> {
    if !backend.has_own_fill_context() {
        return None;
    }
    let fresh = backend.get_meta(handle)?;
    if fresh.kind == meta.kind && saved_origins(&fresh).iter().any(|o| o == page_origin) {
        return None;
    }
    Some(json!({"success": false, "error_type": "origin_mismatch",
        "error": format!("Refused: the saved item changed before the fill and no longer binds {page_origin}. Nothing was resolved or written.")}))
}

/// Mint the backend's one-time code for `handle` and `write` it, both inside
/// `fill_context`, as a password fill is.
///
/// PARITY: `write_backend_code` (upstream lines 51-71). The caller has already
/// checked `origin` against `meta`. Returns the `write` output, the refusal
/// JSON when the in-context re-check fails, or `None` when the backend has
/// no code (or its context failed to open): the caller asks the user.
pub fn write_backend_code<B: VaultBackend>(
    backend: &B,
    handle: &str,
    meta: &VaultItemMeta,
    origin: &str,
    write: impl FnOnce(&str) -> String,
) -> Option<String> {
    if backend.enter_fill_context().is_err() {
        return None;
    }
    if let Some(refusal) = snapshot_refusal(backend, handle, meta, origin) {
        return Some(refusal.to_string());
    }
    let code = backend.resolve_otp(handle).filter(|c| !c.is_empty())?;
    Some(write(&code))
}
