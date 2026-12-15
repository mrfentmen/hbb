//! Lazy forwarding helpers shared by the AIAgent façade and its mixins.
//!
//! PARITY: `agent/lazy_forward.py` @ a6d60ed (whole module, 29 LOC). Upstream
//! resolves `module.name` through `importlib` on every call, so a test
//! `patch("<module>.<name>")` installed after a forwarder was built still
//! intercepts, and the heavy agent modules stay off the import path until
//! first use. Rust has no runtime module imports: the module namespace is a
//! registration table keyed by `(module, name)`, and a forwarder captures only
//! the key. Targets are resolved by [`lazy_attr`] on each call.
//!
//! Divergences:
//! - `*args`/`**kwargs` collapse to `&[serde_json::Value]` positional args.
//! - `patch("<module>.<name>")` becomes [`register`]: replacing a symbol
//!   changes what every existing forwarder resolves on its next call.
//! - Python's `staticmethod` descriptor becomes [`StaticMethodForward`], a
//!   distinct type whose call signature has no `self`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

/// The object `lazy_attr` returns for `module.name`. Positional args mirror
/// upstream `*args`; keyword args are not representable and unused by callers.
pub type Target = Arc<dyn Fn(&[Value]) -> Result<Value, ForwardError> + Send + Sync>;

/// Resolution and call failures at the lazy boundary.
#[derive(Debug, thiserror::Error)]
pub enum ForwardError {
    #[error("lazy symbol {0}.{1} is not registered")]
    NotRegistered(String, String),
    #[error("lazy target call failed: {0}")]
    Call(String),
}

#[derive(Default)]
struct RegistryState {
    symbols: HashMap<(String, String), Target>,
}

static REGISTRY: OnceLock<Mutex<RegistryState>> = OnceLock::new();

fn registry() -> &'static Mutex<RegistryState> {
    REGISTRY.get_or_init(|| Mutex::new(RegistryState::default()))
}

/// Register (or replace) the target for `module.name`. Replacement is the
/// Rust equivalent of `patch("<module>.<name>")`: existing forwarders pick it
/// up on their next call.
pub fn register(module: &str, name: &str, target: Target) {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .symbols
        .insert((module.to_owned(), name.to_owned()), target);
}

/// PARITY: `lazy_attr(module, name)` (upstream lines 9-11). Reads the live
/// namespace at call time; never captured by a forwarder.
pub fn lazy_attr(module: &str, name: &str) -> Result<Target, ForwardError> {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .symbols
        .get(&(module.to_owned(), name.to_owned()))
        .cloned()
        .ok_or_else(|| ForwardError::NotRegistered(module.to_owned(), name.to_owned()))
}

/// Key and shared call body of both upstream forwarder closures.
struct ForwardInner {
    module: String,
    name: String,
}

impl ForwardInner {
    fn new(module: &str, name: &str) -> Self {
        Self {
            module: module.to_owned(),
            name: name.to_owned(),
        }
    }

    /// PARITY: the `lazy_attr(module, name)(...)` call inside both upstream
    /// closures (lines 19 and 22) — resolution happens here, per invocation.
    fn call(&self, receiver: Option<&Value>, args: &[Value]) -> Result<Value, ForwardError> {
        let target = lazy_attr(&self.module, &self.name)?;
        let mut call_args = Vec::with_capacity(args.len() + 1);
        if let Some(value) = receiver {
            call_args.push(value.clone());
        }
        call_args.extend_from_slice(args);
        target(&call_args)
    }

    // PARITY: `forwarder.__name__` and `__doc__` (upstream lines 23-24);
    // `__qualname__` is the same value as `__name__`.
    fn name(&self) -> &str {
        &self.name
    }

    fn doc(&self) -> String {
        format!("Forwarder — see `{}.{}`.", self.module, self.name)
    }
}

/// PARITY: the bound forwarder from `forward(..., static=False)` (upstream
/// lines 20-22, 25). Receives `self` as its first argument.
pub struct MethodForward {
    inner: ForwardInner,
}

impl MethodForward {
    /// Call the target with `receiver` prepended to `args`.
    pub fn call(&self, receiver: &Value, args: &[Value]) -> Result<Value, ForwardError> {
        self.inner.call(Some(receiver), args)
    }

    /// PARITY: `forwarder.__name__` / `__qualname__`.
    pub fn name(&self) -> &str {
        self.inner.name()
    }

    /// PARITY: `forwarder.__doc__`.
    pub fn doc(&self) -> String {
        self.inner.doc()
    }
}

/// PARITY: `staticmethod(forwarder)` from `forward(..., static=True)`
/// (upstream lines 17-19, 25). The call signature has no `self`, so Python's
/// "drops `self`" is enforced by the type.
pub struct StaticMethodForward {
    inner: ForwardInner,
}

impl StaticMethodForward {
    /// Call the target with `args` only; no `self` is ever passed.
    pub fn call(&self, args: &[Value]) -> Result<Value, ForwardError> {
        self.inner.call(None, args)
    }

    /// PARITY: `forwarder.__name__` / `__qualname__`.
    pub fn name(&self) -> &str {
        self.inner.name()
    }

    /// PARITY: `forwarder.__doc__`.
    pub fn doc(&self) -> String {
        self.inner.doc()
    }
}

/// PARITY: the descriptor `forward` returns — a bound method or a static one.
pub enum Forwarder {
    Method(MethodForward),
    Static(StaticMethodForward),
}

/// PARITY: `forward(module, name, *, static=False)` (upstream lines 14-25).
/// Only `module` and `name` are captured; the target is resolved per call.
pub fn forward(module: &str, name: &str, static_: bool) -> Forwarder {
    let inner = ForwardInner::new(module, name);
    if static_ {
        Forwarder::Static(StaticMethodForward { inner })
    } else {
        Forwarder::Method(MethodForward { inner })
    }
}

/// PARITY: `forward_static(module, name)` (upstream lines 28-29) — the same
/// forwarder as `forward(module, name, static=True)`.
pub fn forward_static(module: &str, name: &str) -> StaticMethodForward {
    StaticMethodForward {
        inner: ForwardInner::new(module, name),
    }
}
