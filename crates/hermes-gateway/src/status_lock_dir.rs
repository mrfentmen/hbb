//! The unusable scoped-lock dir report (#134889 W2).
//!
//! PARITY: `gateway/status_lock_dir.py` @ a6d60ed (whole module).
//!
//! Upstream `gateway.status.acquire_scoped_lock` turns a `PermissionError`
//! into this typed, retryable error and reports the dir once per process.
//! This module owns only that report policy and error shape; it does not
//! acquire locks and nothing here reads back into the lock path.
//!
//! Divergence: Rust `io::Error` text (`Permission denied (os error 13)`)
//! differs from Python's `OSError` text (`[Errno 13] Permission denied:
//! 'path'`). The errno, the wrapped text, the lock path, the log target,
//! and the once-per-dir policy keep their upstream shape.

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use log::Level;

/// PARITY: `ScopedLockDirUnusable` (upstream lines 13-21): a
/// `PermissionError` subclass so existing callers keep their handling.
/// Rust carries the three `OSError` arguments as fields instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedLockDirUnusable {
    /// `exc.errno` — kept so callers can classify the error.
    pub errno: Option<i32>,
    /// `f"gateway lock directory is not usable: {exc}"` (`exc` is the
    /// underlying `io::Error` text).
    pub message: String,
    /// `str(lock_dir)` — the directory, not the individual lock file.
    pub lock_dir: PathBuf,
}

impl fmt::Display for ScopedLockDirUnusable {
    /// Python `OSError(errno, strerror, filename)` renders as
    /// `[Errno N] strerror: 'filename'`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.errno {
            Some(errno) => write!(
                f,
                "[Errno {errno}] {}: '{}'",
                self.message,
                self.lock_dir.display()
            ),
            None => write!(f, "{}: '{}'", self.message, self.lock_dir.display()),
        }
    }
}

impl std::error::Error for ScopedLockDirUnusable {}

/// PARITY: `_warned` (upstream line 26). One entry per lexical path, as in
/// Python `set[Path]`; no canonicalization, so two spellings are two dirs.
static WARNED: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

fn warned() -> &'static Mutex<HashSet<PathBuf>> {
    WARNED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// PARITY: `hermes_dir_acl.unusable_dir_remedy` (upstream lines 480-485),
/// inlined because that module is not ported yet. `windows` is the host
/// fact; the caller passes the compile-time target value.
fn unusable_dir_remedy(path: &Path, windows: bool) -> String {
    if windows {
        format!("from an elevated prompt run: icacls \"{}\" /reset /t", path.display())
    } else {
        format!("run: sudo chown -R \"$(id -un)\" \"{}\"", path.display())
    }
}

/// PARITY: `unusable_lock_dir` (upstream lines 29-36). Log *lock_dir* as
/// unusable (WARNING once, then DEBUG) and return the error to raise.
pub fn unusable_lock_dir(lock_dir: &Path, exc: &io::Error) -> ScopedLockDirUnusable {
    let already_reported = {
        let mut warned = warned().lock().unwrap_or_else(|e| e.into_inner());
        let already_reported = warned.contains(lock_dir);
        warned.insert(lock_dir.to_path_buf());
        already_reported
    };
    let level = if already_reported {
        Level::Debug
    } else {
        Level::Warning
    };
    log::log!(
        target: "gateway.status",
        level,
        "Gateway lock directory {} is not usable by this process ({}); it was likely created by an elevated (administrator) Hermes. Platforms that need a token lock stay down until it is repaired. To repair, {}",
        lock_dir.display(),
        exc,
        unusable_dir_remedy(lock_dir, cfg!(windows))
    );
    ScopedLockDirUnusable {
        errno: exc.raw_os_error(),
        message: format!("gateway lock directory is not usable: {exc}"),
        lock_dir: lock_dir.to_path_buf(),
    }
}

/// PARITY: `unusable_lock_dir_recovered` (upstream lines 39-41). A lock
/// was taken in *lock_dir*: warn again if it becomes unusable later.
pub fn unusable_lock_dir_recovered(lock_dir: &Path) {
    warned()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(lock_dir);
}

/// PARITY: `reset_unusable_lock_dir_reports` (upstream lines 44-46).
/// Forget every report (a fresh process's view; tests).
pub fn reset_unusable_lock_dir_reports() {
    warned().lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// PARITY: `unusable_lock_dir_reported` (upstream lines 49-50).
pub fn unusable_lock_dir_reported(lock_dir: &Path) -> bool {
    warned()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(lock_dir)
}
