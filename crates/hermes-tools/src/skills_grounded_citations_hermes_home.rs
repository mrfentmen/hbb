//! Standalone `HERMES_HOME` resolver for skill scripts, ported from
//! `skills/research/grounded-citations/scripts/_hermes_home.py` @ a6d60ed.
//!
//! Upstream contract (fallback arm, the only arm with oracle tests via
//! `tests/skills/test_grounded_citations_skill.py::test_cli_ledger_path_defaults_under_hermes_home`):
//! trimmed non-empty `HERMES_HOME` wins, otherwise `~/.hermes`.
//!
//! DOCUMENTED DIVERGENCE (`hermes_constants`-preference seam):
//! - Upstream tries `from hermes_constants import get_hermes_home` first, so
//!   inside the Hermes process it inherits profile resolution, platform
//!   defaults, and any future enhancement. The `except` fallback above runs
//!   only when `hermes_constants` is not importable (system Python, nix env,
//!   CI).
//! - Rust always uses the standalone resolver here: trimmed `HERMES_HOME`
//!   else `~/.hermes` (tilde-expanded). It deliberately does NOT delegate to
//!   `hermes_constants::home::get_hermes_home`, which is platform-aware
//!   (Windows `%LOCALAPPDATA%/hermes`) and profile-aware. Same inputs give
//!   the same path on POSIX; Windows `%LOCALAPPDATA%` layouts are the known
//!   divergence. Callers that need the full platform/profile contract must
//!   use `hermes_constants` or `file_safety::hermes_home_path` instead.

use std::path::{Path, PathBuf};

/// Resolve the Hermes home from an explicit env value and an explicit user home.
///
/// Pure helper so tests pass temp dirs without touching process env.
/// Production must call [`get_hermes_home`] instead (never a fixture).
pub fn hermes_home_from_env(env_val: Option<&str>, user_home: &Path) -> PathBuf {
    match env_val.map(str::trim) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => user_home.join(".hermes"),
    }
}

/// Default home with no env override: `~/.hermes` (tilde-expanded).
pub fn default_hermes_home() -> PathBuf {
    PathBuf::from(shellexpand::tilde("~/.hermes").into_owned())
}

/// Standalone `get_hermes_home()`: trimmed `HERMES_HOME` else `~/.hermes`.
pub fn get_hermes_home() -> PathBuf {
    let env_val = std::env::var("HERMES_HOME").ok();
    match env_val.as_deref().map(str::trim) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => default_hermes_home(),
    }
}
