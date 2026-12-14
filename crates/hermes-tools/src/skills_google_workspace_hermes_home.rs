//! Standalone `HERMES_HOME` resolver for google-workspace skill scripts,
//! ported from `skills/productivity/google-workspace/scripts/_hermes_home.py`
//! @ a6d60ed (42 LOC).
//!
//! Upstream contract (fallback arm, the arm with oracle coverage via the
//! scripts that import it: `google_api.py` and `gws_bridge.py` call
//! `get_hermes_home()` for the token path, `setup.py` calls
//! `display_hermes_home()` for the profile-scoped token message):
//! trimmed non-empty `HERMES_HOME` wins, otherwise `~/.hermes`;
//! display shortens a home under the user home to `~/...`, else verbatim.
//!
//! RELATIONSHIP to the sibling port `skills_grounded_citations_hermes_home`
//! (row 6, open PR `agent/opencode-2/skills-research-grounded-citations-scripts-_hermes_home`,
//! not on `origin/main`): the two upstream files share the `get_hermes_home`
//! fallback but are NOT identical — only the google-workspace copy also
//! defines `display_hermes_home()`. This module ports the google-workspace
//! copy whole, including display; it does not reuse the sibling module so
//! each inventory key keeps its own upstream file as ground truth.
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
//!   (Windows `%LOCALAPPDATA%/hermes`) and profile-aware, nor to
//!   `file_safety::hermes_home_path` (same full contract). Same inputs give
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

/// Display form of an explicit home against an explicit user home.
///
/// Pure helper so tests pass temp dirs without touching process env.
/// Production must call [`display_hermes_home`] instead (never a fixture).
///
/// Edge note: when `home == user_home`, upstream's fallback yields `"~/."`
/// (`relative_to` gives `"."`); this returns the home verbatim, matching the
/// existing Rust convention in `hermes_constants::paths::display_hermes_home`.
/// No caller pins the `~/." spelling (only `setup.py` prints it).
pub fn display_hermes_home_for(home: &Path, user_home: &Path) -> String {
    if let Ok(rel) = home.strip_prefix(user_home) {
        if !rel.as_os_str().is_empty() {
            return format!("~/{}", rel.to_string_lossy());
        }
    }
    home.to_string_lossy().into_owned()
}

/// Standalone `display_hermes_home()`: `~/`-shortened when under the user
/// home, otherwise the verbatim path.
pub fn display_hermes_home() -> String {
    let home = get_hermes_home();
    match dirs_user_home() {
        Some(uh) => display_hermes_home_for(&home, &uh),
        None => home.to_string_lossy().into_owned(),
    }
}

fn dirs_user_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| {
            if cfg!(windows) {
                std::env::var_os("USERPROFILE").map(PathBuf::from)
            } else {
                None
            }
        })
}
