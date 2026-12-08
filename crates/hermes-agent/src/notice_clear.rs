//! Delivery of a `notification.clear` to a driver's `notice_clear_callback`.
//!
//! PARITY: `agent/notice_clear.py` @ a6d60ed (whole module).
//!
//! Upstream calls the callback exactly once: with `scope=` when the payload
//! carries a scope and the callable's signature takes it, otherwise with the
//! key alone. Rust cannot run `inspect.signature`, so the caller resolves the
//! callable once and declares support via [`NoticeClearCallback::takes_scope`].
//! The `lru_cache(maxsize=256)` and the unhashable-callable fallback have no
//! Rust counterpart; neither does `getattr(callback, "__func__", ...)`, which
//! only unwraps Python bound methods.

/// A resolved callback plus the result of the upstream signature probe.
#[derive(Clone, Copy)]
pub struct NoticeClearCallback<'a> {
    /// Called with `(key, scope)`. `scope` is `None` on the legacy arm,
    /// matching Python's `callback(key)` call.
    pub invoke: &'a dyn Fn(&str, Option<&str>),
    /// PARITY: `_signature_takes_scope(fn)` — true when the callable accepts a
    /// `scope` keyword (named non-positional-only parameter or `**kwargs`).
    pub takes_scope: bool,
}

/// Call a driver's clear callback exactly once.
///
/// PARITY: `deliver_notice_clear` (upstream lines 16-28). A callback error
/// propagates to the caller; no alternate call is attempted.
pub fn deliver_notice_clear(callback: NoticeClearCallback<'_>, key: &str, scope: Option<&str>) {
    let scope = scope.filter(|_| callback.takes_scope);
    (callback.invoke)(key, scope);
}
