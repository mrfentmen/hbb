//! Host platform facts (`hermes_platform/host/*`).
//!
//! Cached facts about the machine running this Python process.
//!
//! Facts use hardware sources without environment-variable input or subprocesses.
//!
//! PARITY: `hermes_platform/host/__init__.py` @ a6d60ed (package root). The
//! upstream root has no code of its own beyond its export contract:
//!
//! ```python
//! from hermes_platform.host.facts import interactive_session, windows_session_id
//!
//! __all__ = ["interactive_session", "windows_session_id"]
//! ```
//!
//! ## Pending sibling rows
//!
//! Both exported names are implemented in `hermes_platform/host/facts.py`,
//! whose row (`hermes_platform.host.facts`, with its `darwin_pci` dependency)
//! is a separate unmerged branch. Until that row lands here, this module
//! declares no `facts` submodule and holds no stub for the two re-exports;
//! the re-export half of this root is exactly:
//!
//! ```ignore
//! pub use facts::{interactive_session, windows_session_id};
//! ```
//!
//! [`ALL`] pins the contract that re-export must satisfy.

pub mod darwin_pci;
pub mod gpu_adapters;

/// Upstream `__all__`: the complete public surface of the
/// `hermes_platform.host` package root — the two names it re-exports from
/// `hermes_platform.host.facts`.
pub const ALL: [&str; 2] = ["interactive_session", "windows_session_id"];

#[cfg(test)]
mod tests {
    use super::ALL;

    #[test]
    fn all_matches_upstream_init() {
        // Verbatim export list from `hermes_platform/host/__init__.py` @ a6d60ed.
        assert_eq!(ALL, ["interactive_session", "windows_session_id"]);
    }
}
