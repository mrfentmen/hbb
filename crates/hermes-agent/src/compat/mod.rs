//! Old module names keep importing after a module moves.
//!
//! PARITY: `hermes_agent/compat/__init__.py` @ a6d60ed (whole module, 18
//! lines: the module docstring and `install()`).
//!
//! `install()` puts the non-strict compat finder at the front of
//! `sys.meta_path`, once per process. Stdlib only and idempotent: a finder
//! already installed is kept — the guard accepts any finder whose type is
//! named `Finder` from a module under `hermes_agent.compat`, so the strict
//! `hermes_agent.compat.finder.Finder(_COMPAT_MOVES, strict=True)` that
//! `tests/conftest.py` inserts at the front counts, and a second `install()`
//! is a no-op.
//!
//! # Divergence — the Python import machinery
//!
//! Rust has no `sys.meta_path`, so the chain is an explicit argument
//! ([`MetaPathFinder`] entries carrying exactly the class identity the guard
//! reads: `type(finder).__name__` and `type(finder).__module__`), matching
//! the explicit-adapter convention of [`crate::interrupt_compat`] and
//! `compat::finder`. The `insert(0, ...)` front-of-chain position semantics
//! are kept; owning one process-wide chain is the future entry point's job
//! (the guard is what makes repeated calls once-per-process safe).
//!
//! # Divergence — the lazy imports
//!
//! Upstream imports `hermes_agent.compat.finder.Finder` and
//! `hermes_agent.compat.moves.MOVES` inside `install()` and builds
//! `Finder(MOVES)` only when the guard allows an install. Those names belong
//! to sibling rows not present on this branch, so the construction arrives as
//! the [`FnOnce`] `make_finder` argument. The lazy-when-needed shape is
//! preserved: the builder runs only on the install path, never on the
//! already-installed return. When the sibling rows merge, the entry point
//! wires `install(&mut meta_path, || Finder::new(MOVES...))`.
//!
//! # Pending sibling rows
//!
//! This branch is self-contained: `mod.rs` declares only what this row (the
//! package `__init__`) ports. Upstream `__init__.py` has no `__all__` and no
//! module-level re-exports — the `Finder`/`MOVES` imports are function-local
//! — so nothing beyond the submodules themselves is pending on this surface:
//!
//! - `hermes_agent.compat.finder` → `pub mod finder;` here, branch
//!   `agent/vibe/compat-finder`;
//! - `hermes_agent.compat.moves` → `pub mod moves;` here, branch
//!   `agent/vibe/compat-moves`;
//! - `hermes_agent.compat.paths`, `hermes_agent.compat.required_names`,
//!   `hermes_agent.compat.loaded_modules` → their own rows.

/// One `sys.meta_path` entry, as far as `install()` observes it: the finder's
/// class identity.
///
/// PARITY: `type(finder).__name__` / `type(finder).__module__` — the only
/// parts of a finder `install()` touches; it never calls the finder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaPathFinder {
    /// PARITY: `type(finder).__name__`.
    pub type_name: String,
    /// PARITY: `type(finder).__module__`.
    pub type_module: String,
}

/// Put the non-strict compat finder at the front of `meta_path`, once per
/// process.
///
/// PARITY: `install` (upstream lines 7-18). `make_finder` stands in for the
/// lazy `from hermes_agent.compat.finder import Finder` +
/// `from hermes_agent.compat.moves import MOVES` then `Finder(MOVES)` arm
/// (upstream lines 15-16, 18) and runs only when the guard allows an
/// install. The guard keeps any already installed compat finder — including
/// the strict one the test suite inserts — in its place.
pub fn install(meta_path: &mut Vec<MetaPathFinder>, make_finder: impl FnOnce() -> MetaPathFinder) {
    // PARITY: `if any(type(finder).__name__ == "Finder" and
    // type(finder).__module__.startswith("hermes_agent.compat")
    // for finder in sys.meta_path): return` (upstream lines 12-14) — the
    // plain prefix match is upstream's exact predicate (no dot boundary).
    if meta_path.iter().any(|finder| {
        finder.type_name == "Finder" && finder.type_module.starts_with("hermes_agent.compat")
    }) {
        return;
    }
    meta_path.insert(0, make_finder());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The non-strict finder `install()` builds upstream:
    /// `hermes_agent.compat.finder.Finder(MOVES)`, as class identity.
    fn compat_finder() -> MetaPathFinder {
        MetaPathFinder {
            type_name: "Finder".to_string(),
            type_module: "hermes_agent.compat.finder".to_string(),
        }
    }

    /// A stdlib-style non-compat finder already on `sys.meta_path`.
    fn ordinary(name: &str) -> MetaPathFinder {
        MetaPathFinder {
            type_name: name.to_string(),
            type_module: "importlib.machinery".to_string(),
        }
    }

    /// PARITY: upstream lines 15-16, 18 — a fresh chain gets exactly one
    /// built finder, at the front, with the pre-existing finders kept in
    /// order behind it; the lazy imports run only here.
    #[test]
    fn fresh_chain_installs_the_built_finder_at_the_front() {
        let mut meta_path = vec![ordinary("PathFinder"), ordinary("FileFinder")];
        let mut builds = 0;
        install(&mut meta_path, || {
            builds += 1;
            compat_finder()
        });
        assert_eq!(builds, 1);
        assert_eq!(meta_path.len(), 3);
        assert_eq!(meta_path[0], compat_finder());
        assert_eq!(meta_path[1], ordinary("PathFinder"));
        assert_eq!(meta_path[2], ordinary("FileFinder"));
    }

    /// PARITY: upstream lines 12-14 with the finder `install()` itself put on
    /// the chain — the second call is a no-op and the builder never runs.
    #[test]
    fn second_install_is_a_no_op() {
        let mut meta_path = Vec::new();
        let mut builds = 0;
        install(&mut meta_path, || {
            builds += 1;
            compat_finder()
        });
        install(&mut meta_path, || {
            builds += 1;
            compat_finder()
        });
        assert_eq!(builds, 1);
        assert_eq!(meta_path.len(), 1);
        assert_eq!(meta_path[0], compat_finder());
    }

    /// PARITY: the docstring's "A finder already installed (the strict one in
    /// tests) is kept" — `tests/conftest.py` inserts
    /// `hermes_agent.compat.finder.Finder(_COMPAT_MOVES, strict=True)`, whose
    /// class identity is the same `Finder` from `hermes_agent.compat.finder`,
    /// so `install()` keeps it in place instead of prepending its own.
    #[test]
    fn the_strict_finder_the_tests_installed_is_kept() {
        let strict = compat_finder();
        let mut meta_path = vec![strict.clone(), ordinary("PathFinder")];
        let mut builds = 0;
        install(&mut meta_path, || {
            builds += 1;
            compat_finder()
        });
        assert_eq!(builds, 0);
        assert_eq!(meta_path.len(), 2);
        assert_eq!(meta_path[0], strict);
        assert_eq!(meta_path[1], ordinary("PathFinder"));
    }

    /// PARITY: upstream lines 12-13 — the guard needs both the type name
    /// `"Finder"` and a `type(finder).__module__` under `hermes_agent.compat`.
    /// A different class name or a module outside the package does not count.
    #[test]
    fn a_non_compat_finder_does_not_block_the_install() {
        for impostor in [
            MetaPathFinder {
                type_name: "StrictFinder".to_string(),
                type_module: "hermes_agent.compat.finder".to_string(),
            },
            MetaPathFinder {
                type_name: "Finder".to_string(),
                type_module: "tests.hermes_agent.test_compat_finder".to_string(),
            },
        ] {
            let mut meta_path = vec![impostor];
            let mut builds = 0;
            install(&mut meta_path, || {
                builds += 1;
                compat_finder()
            });
            assert_eq!(builds, 1);
            assert_eq!(meta_path[0], compat_finder());
            assert_eq!(meta_path.len(), 2);
        }
    }

    /// PARITY: upstream line 13 is a plain `startswith("hermes_agent.compat")`
    /// — no dot boundary. A module name that merely shares the prefix
    /// satisfies the guard exactly as upstream's does.
    #[test]
    fn the_guard_is_the_plain_upstream_prefix_match() {
        let mut meta_path = vec![MetaPathFinder {
            type_name: "Finder".to_string(),
            type_module: "hermes_agent.compatlike".to_string(),
        }];
        let mut builds = 0;
        install(&mut meta_path, || {
            builds += 1;
            compat_finder()
        });
        assert_eq!(builds, 0);
        assert_eq!(meta_path.len(), 1);
    }

    /// PARITY: `install() -> None` (upstream line 7) — the unit return, and
    /// the module's only module-level callable (`__init__.py` has no `__all__`
    /// and no module-level re-exports), asserted through the exact signature.
    #[test]
    fn the_surface_is_install_to_none() {
        let mut meta_path = Vec::new();
        let (): () = install(&mut meta_path, compat_finder);
        assert_eq!(meta_path.len(), 1);
    }
}
pub mod finder;
pub mod loaded_modules;
pub mod moves;
pub mod paths;
pub mod required_names;

pub use loaded_modules::rebind_loaded_modules;
pub use moves::MOVES;
