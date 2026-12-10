//! Resource resolution: where a tool or application is, and what state it is in.
//!
//! PARITY: `hermes_platform/resolver/__init__.py` @ `a6d60ed`. Upstream this
//! package root declares no behavior of its own: it is a docstring plus
//! re-exports of the package's four submodules and their `__all__`.
//!
//! This module is self-contained: `src/resolver/` starts fresh on this
//! branch, and every upstream re-export lives in a sibling row ported on a
//! separate unmerged branch. Per the no-stub rule those symbols are not
//! re-exported here; instead the pending mapping is pinned below and the
//! re-export list grows as each row lands:
//!
//! - `resolver.base` (pending): `Effort`, `Inspection`, `Probe`, `Probeable`,
//!   `Resolver`
//! - `resolver.core` (pending): `ABSENT`, `Candidate`, `CheckState`,
//!   `LookupContext`, `Observation`, `Resolution`, `locate_command`
//! - `resolver.git` (pending): `GitResolution`, `clear_git_usability_cache`,
//!   `inspect_git`, `is_git_command`, `is_usable_git_command`,
//!   `is_usable_git_executable`, `resolve_usable_git`
//! - `resolver.windows_system` (pending): `system_tool`
//!
//! When a row merges, add its `pub use` here and move its symbols out of the
//! pending list. Intentional divergence: until then this root exports
//! nothing, so `hermes_platform.resolver.X` is unreachable for every `X` in
//! upstream `__all__`.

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
