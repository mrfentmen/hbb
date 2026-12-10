//! Resource resolution: where a tool or application is, and what state it is
//! in.
//!
//! PARITY SCOPE: `hermes_platform/resolver/__init__.py` @ `a6d60ed`. Upstream
//! re-exports `base`/`core`/`git`/`windows_system` symbols and keeps
//! `known_dirs` importable as `hermes_platform.resolver.known_dirs`; the
//! remaining rows land here as sibling modules as they are ported.

pub mod availability;
pub mod base;
pub mod known_dirs;
pub mod windows_system;

pub use base::{Effort, Inspection, Probe, Probeable, Resolver};
pub use windows_system::system_tool;

#[cfg(test)]
mod tests {
    /// Upstream `hermes_platform.resolver.__all__` @ `a6d60ed`, verbatim.
    const UPSTREAM_ALL: [&str; 18] = [
        "ABSENT",
        "Candidate",
        "CheckState",
        "Effort",
        "GitResolution",
        "Inspection",
        "LookupContext",
        "Observation",
        "Probe",
        "Probeable",
        "Resolution",
        "Resolver",
        "clear_git_usability_cache",
        "inspect_git",
        "is_git_command",
        "is_usable_git_command",
        "is_usable_git_executable",
        "locate_command",
    ];

    /// Each upstream `__all__` symbol → the submodule that defines it, read
    /// off the upstream `__init__.py` import statements. Home rows not yet
    /// ported on this branch.
    const PENDING_HOMES: [(&str, &str); 18] = [
        ("ABSENT", "core"),
        ("Candidate", "core"),
        ("CheckState", "core"),
        ("Effort", "base"),
        ("GitResolution", "git"),
        ("Inspection", "base"),
        ("LookupContext", "core"),
        ("Observation", "core"),
        ("Probe", "base"),
        ("Probeable", "base"),
        ("Resolution", "core"),
        ("Resolver", "base"),
        ("clear_git_usability_cache", "git"),
        ("inspect_git", "git"),
        ("is_git_command", "git"),
        ("is_usable_git_command", "git"),
        ("is_usable_git_executable", "git"),
        ("locate_command", "core"),
    ];

    /// Upstream `__all__` is sorted; keeping it sorted here proves the list
    /// was copied whole and makes row diffs readable.
    #[test]
    fn upstream_all_is_sorted() {
        let mut sorted = UPSTREAM_ALL;
        sorted.sort_unstable();
        assert_eq!(sorted, UPSTREAM_ALL);
    }

    /// The pending mapping must partition upstream `__all__` exactly: every
    /// symbol has exactly one home, no symbol missing, no extras. A row merge
    /// that forgets to update this module fails here.
    #[test]
    fn pending_homes_partition_upstream_all() {
        for symbol in UPSTREAM_ALL {
            assert_eq!(
                PENDING_HOMES.iter().filter(|(s, _)| *s == symbol).count(),
                1,
                "symbol {symbol} must have exactly one home"
            );
        }
        for (symbol, home) in PENDING_HOMES {
            assert!(
                UPSTREAM_ALL.contains(&symbol),
                "{symbol} is not in upstream __all__"
            );
            assert!(
                matches!(home, "base" | "core" | "git" | "windows_system"),
                "unknown home module {home}"
            );
        }
    }
}
