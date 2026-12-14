//! Resolved-home test for `agent.redact`'s `config.yaml` secret-file detection.
//!
//! PARITY: `agent/redact_hermes_home.py` @ a6d60ed (29 LOC). Upstream reaches
//! this helper only for a `config.yaml` basename from `_is_secret_file_arg`, so
//! the resolve cost stays off the per-token command scan; the basename gate
//! belongs to that caller, not here.
//!
//! PORT SEAMS:
//! - Upstream reads the hosted scope from a bound context var through
//!   `sandbox_lexical_path`; no Rust scope type exists at this pin, so the
//!   hosted verdict is passed in explicitly (`hosted = true` means the path
//!   names a file in a remote sandbox, never on this host).
//! - `os.path.realpath` is non-strict: a missing path resolves lexically
//!   (`hermes_constants::resolve_tolerant`). The upstream
//!   `except (OSError, ValueError)` arm has one Rust analog — a path with an
//!   embedded NUL byte, which Python's realpath rejects with `ValueError`.
//! - `os.path.normcase` is identity on POSIX and lowercasing on Windows;
//!   `Path::starts_with` gives the same component-boundary check as
//!   `target == base || target.starts_with(base + os.sep)`.

use std::path::{Component, Path, PathBuf};

use hermes_constants::resolve_tolerant;
use hermes_tools::hermes_dirs;

/// True when a `config.yaml` path sits under the active Hermes home or root.
///
/// A hosted path is judged as written (lexically); a local path is expanded
/// and resolved on this host first.
///
/// PARITY: `_is_under_hermes_home` (upstream lines 6–29).
pub fn is_under_hermes_home(path: &str, hosted: bool) -> bool {
    let target = match resolve_target(path, hosted) {
        Some(p) => p,
        None => return false,
    };
    hermes_dirs().iter().any(|home| target.starts_with(normcase(home)))
}

fn resolve_target(path: &str, hosted: bool) -> Option<PathBuf> {
    let judged = if hosted {
        // posixpath.normpath: this host's symlinks and existence say nothing
        // about a file in the agent's sandbox, so never stat or resolve it.
        lexical_norm(path)
    } else {
        if path.as_bytes().contains(&0) {
            // os.path.realpath raises ValueError on an embedded NUL byte.
            return None;
        }
        let expanded = expand_user(path);
        // realpath makes a relative path absolute against the current dir.
        let absolute = if expanded.is_absolute() {
            expanded
        } else {
            std::env::current_dir()
                .unwrap_or_default()
                .join(expanded)
        };
        resolve_tolerant(&absolute)
    };
    Some(normcase(&judged))
}

/// POSIX lexical normalization: collapse `.`/`..`/repeated separators without
/// touching the filesystem (the hosted equivalent of `posixpath.normpath`).
fn lexical_norm(path: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in Path::new(path).components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `os.path.expanduser` for the leading `~` forms.
fn expand_user(path: &str) -> PathBuf {
    let home = || {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
    };
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        if let Some(home) = home() {
            return home.join(rest);
        }
    } else if path == "~" {
        if let Some(home) = home() {
            return home;
        }
    }
    PathBuf::from(path)
}

fn normcase(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        PathBuf::from(text.replace('/', "\\").to_lowercase())
    } else {
        PathBuf::from(text.into_owned())
    }
}
