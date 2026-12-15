//! Cron: import path of the restart-safe external worker.
//!
//! PARITY: `cron/scheduler_worker_env.py` @ a6d60ed and the PYTHONPATH pin
//! cases in `tests/cron/test_restart_safe_worker.py`.
//!
//! The worker is spawned as `python -m cron.scheduler`, so nothing bootstraps
//! the gateway's checkout onto its import path. The shared subprocess
//! sanitizer strips Hermes-owned PYTHONPATH entries for user children; this
//! child *is* Hermes, so the checkout is pinned onto the sanitized env after
//! it is built — never rebuilt from the process environment. On a self-managed
//! install the committed dependency generation's site-packages is restored
//! too, between the checkout and the sanitizer-kept entries.
//!
//! Divergence: Python discovers its interpreter's `purelib` via `sysconfig`
//! and the committed generation via PM's `runtime_facts.json`. A Rust crate
//! owns neither, so [`pin_hermes_tree_on_pythonpath`] takes both as inputs;
//! the caller's PM integration resolves them. Nothing is invented when there
//! is no committed generation.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// `os.pathsep` (`;` on Windows, `:` elsewhere).
const PATH_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

fn resolved(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn split_entries(value: &str) -> Vec<String> {
    value
        .split(PATH_SEPARATOR)
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Prepend `repo_root` — and, when this runner has one, the committed
/// dependency generation's site-packages — to the worker env's own PYTHONPATH.
///
/// Skipped when the checkout is already the interpreter's `purelib`: under a
/// wheel / pipx / uv-tool install `cron/` lives in site-packages itself, and
/// pinning it would hoist site-packages ahead of the stdlib.
///
/// Order (checkout, generation, sanitizer-kept) mirrors PM's own `sys.path`,
/// and duplicates are dropped at their first position. Only `worker_env` is
/// modified; the process environment is never read or written.
pub fn pin_hermes_tree_on_pythonpath(
    worker_env: &mut BTreeMap<String, String>,
    repo_root: &Path,
    installed_purelib: Option<&Path>,
    committed_dependency_site_packages: Option<&Path>,
) {
    if installed_purelib.is_some_and(|purelib| resolved(purelib) == resolved(repo_root)) {
        return;
    }
    let existing = worker_env
        .get("PYTHONPATH")
        .map(|value| split_entries(value))
        .unwrap_or_default();
    let mut pinned = vec![repo_root.display().to_string()];
    if let Some(dependency) = committed_dependency_site_packages {
        pinned.push(dependency.display().to_string());
    }

    let mut seen = HashSet::new();
    let combined: Vec<String> = pinned
        .into_iter()
        .chain(existing)
        .filter(|entry| seen.insert(entry.clone()))
        .collect();
    let separator = PATH_SEPARATOR.to_string();
    worker_env.insert("PYTHONPATH".to_owned(), combined.join(&separator));
}
