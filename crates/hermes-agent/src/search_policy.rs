//! Shared directory-pruning policy for broad recursive scans.
//!
//! PARITY: `agent/search_policy.py` @ a6d60ed (whole module, lines 1-34).
//!
//! These names identify version-control internals, dependency trees, generated
//! artifacts, caches, and backup copies that are not useful results for broad
//! agent-facing discovery. The same set is used by context discovery and search
//! probes; adding a directory here protects every broad recursive consumer.
//! Explicit search callers may still target one of these paths directly.

/// PARITY: `SEARCH_PRUNE_DIR_NAMES` (upstream lines 15-34), in source order.
/// Upstream is a `frozenset`, so order carries no meaning; consumers that need
/// a stable order sort it, as `file_operations_search._search_prune_glob_args`
/// does with `sorted(...)`.
pub const SEARCH_PRUNE_DIR_NAMES: &[&str] = &[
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
    // Archived trees: stale copies of projects that used to be live workspaces
    // (~/.hermes/skills/.archive/ holds dozens of retired skills, each of which
    // can carry an AGENTS.md — #76902).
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
];

/// Whether one directory name is pruned by the shared policy.
///
/// PARITY: Python `name in SEARCH_PRUNE_DIR_NAMES` — exact, case-sensitive
/// membership against a single directory name, never a full path.
pub fn is_search_prune_dir_name(name: &str) -> bool {
    SEARCH_PRUNE_DIR_NAMES.contains(&name)
}
