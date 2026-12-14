//! Parity tests for `agent/search_policy.py` @ a6d60ed.
//!
//! Oracle: the excluded-directory rows of
//! `tests/agent/test_subdirectory_hints.py::TestExcludedDirectories`, which
//! parametrize over `sorted(SEARCH_PRUNE_DIR_NAMES)` and assert a hint under
//! every excluded name is skipped; plus `tools/file_operations_search.py`,
//! which builds its rg prune globs from the same set.

use hermes_agent::search_policy::{is_search_prune_dir_name, SEARCH_PRUNE_DIR_NAMES};
use std::path::Path;

/// Every name from the pinned upstream frozenset stays pruned.
#[test]
fn upstream_prune_names_are_all_excluded() {
    for name in [
        // Version-control internals.
        ".git",
        ".hg",
        ".svn",
        // Dependency and vendored trees.
        "node_modules",
        "venv",
        ".venv",
        "site-packages",
        "dist-packages",
        "vendor",
        "third_party",
        // Generated/build output.
        "build",
        "dist",
        "target",
        "out",
        "coverage",
        ".next",
        ".turbo",
        ".parcel-cache",
        ".nuxt",
        ".svelte-kit",
        // Archived trees.
        ".archive",
        // Python and package-manager caches.
        "__pycache__",
        ".cache",
        ".Trash",
        ".tox",
        ".nox",
        ".mypy_cache",
        ".pytest_cache",
        ".ruff_cache",
        ".npm",
        ".yarn",
        ".pnpm-store",
        ".gradle",
        ".m2",
        ".nuget",
        // Backup copies.
        "backups",
        "backup",
        ".backups",
    ] {
        assert!(is_search_prune_dir_name(name), "not pruned: {name}");
        assert!(SEARCH_PRUNE_DIR_NAMES.contains(&name), "missing: {name}");
    }
}

/// Ordinary project directories and near-misses are not pruned. Membership is
/// a whole-name, case-sensitive match — the policy is name-based so it works
/// for local and remote shell backends alike.
#[test]
fn ordinary_and_near_miss_names_are_not_excluded() {
    for name in [
        "backend",
        "src",
        "pkg",
        "myproject",
        "venv2",
        "node_modules_old",
        "builds",
        "dist-built",
        "BACKUPS",
        ".trash",
        ".Git",
        "cache",
        "archive",
        "third-party",
        "site_packages",
        "",
        "nested/name",
        "./.git",
    ] {
        assert!(!is_search_prune_dir_name(name), "wrongly pruned: {name}");
    }
}

/// The set has no duplicate entries and every entry is a single directory
/// component — the shared contract both consumers depend on.
#[test]
fn entries_are_unique_single_directory_names() {
    let mut seen = std::collections::BTreeSet::new();
    for name in SEARCH_PRUNE_DIR_NAMES {
        assert!(!name.is_empty());
        assert!(!name.contains('/'));
        assert!(!name.contains('\\'));
        assert!(seen.insert(*name), "duplicate: {name}");
        assert!(is_search_prune_dir_name(*name));
    }
}

/// Consumer shape from `TestExcludedDirectories`: any pruned ancestor component
/// blocks the walk, while a working dir nested under a pruned name still sees
/// its own subdirectories.
#[test]
fn pruned_ancestor_blocks_descendant_but_working_dir_stays_eligible() {
    let pruned_path = Path::new("tmp/backups/2026/proj/f.py");
    assert!(pruned_path
        .components()
        .any(|c| is_search_prune_dir_name(&c.as_os_str().to_string_lossy())));

    let working_root = Path::new("tmp/vendor/myproject");
    let nested = Path::new("tmp/vendor/myproject/pkg/f.py");
    let relative = nested.strip_prefix(working_root).unwrap();
    assert!(!relative
        .components()
        .any(|c| is_search_prune_dir_name(&c.as_os_str().to_string_lossy())));
}
