//! Hermes execution-environment backends package.
//!
//! PARITY: `terminal_backends/__init__.py` @ a6d60ed (whole module, 12 LOC).
//! Upstream is a facade: it rebinds modules the process loaded under the old
//! `tools.environments*` names, then re-exports `BaseEnvironment` as its only
//! public name (`__all__`).
//!
//! DOCUMENTED DIVERGENCE: Rust has no `sys.modules` and no import-time module
//! rebinding; the static module graph binds once at compile time, so the
//! upstream `rebind_loaded_modules(__name__)` call has no counterpart here.
//! `BaseEnvironment` is not re-exported until the separate
//! `terminal_backends.environment` row lands; no stand-in type is defined.
//! The observable facade surface (`__name__`, `__all__`) is kept as data so
//! callers and parity tests can pin it.

/// Upstream `__name__`, the package argument to `rebind_loaded_modules`.
pub const PACKAGE: &str = "terminal_backends";

/// Upstream `__all__`: the one name the package exports, in declaration order.
pub const ALL: [&str; 1] = ["BaseEnvironment"];

/// Whether `name` is in the package's public surface (`__all__`).
pub fn is_exported(name: &str) -> bool {
    ALL.contains(&name)
}
