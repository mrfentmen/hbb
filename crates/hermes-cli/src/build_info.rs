//! Code identity shim for old updater callers.
//!
//! PARITY: `hermes_cli/build_info.py` @ a6d60ed (whole module, 7 lines).
//! Live identity is owned by `version_info`; this shim deliberately certifies
//! no checkout and ignores `refresh`, so old updater work is suppressed until
//! relaunch.
//!
//! The legacy build-SHA helpers below predate the shim and remain for callers
//! that read `.hermes_build_sha` directly.

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// PARITY: `get_code_identity(refresh: bool = False)` — a constant unknown
/// identity, not a certification of the current checkout.
pub fn get_code_identity(_refresh: bool) -> Map<String, Value> {
    Map::from_iter([
        ("sha".into(), Value::Null),
        ("short_sha".into(), Value::Null),
        ("version".into(), Value::Null),
        ("source".into(), Value::String("unknown".into())),
    ])
}

/// Default truncation width, matching `get_build_sha(short: int = 8)`.
pub const DEFAULT_SHORT: usize = 8;

/// PARITY: `_BUILD_SHA_FILE` (upstream line 31).
///
/// `HERMES_BUILD_SHA_FILE` overrides the compile-time repository root so a
/// packaged install can point at its own metadata file.
pub fn build_sha_file() -> PathBuf {
    if let Some(override_path) = std::env::var_os("HERMES_BUILD_SHA_FILE") {
        let path = PathBuf::from(override_path);
        if !path.as_os_str().is_empty() {
            return path;
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(|root| root.join(".hermes_build_sha"))
        .unwrap_or_else(|| PathBuf::from(".hermes_build_sha"))
}

/// Read the baked-in build SHA from [`build_sha_file`].
///
/// PARITY: `get_build_sha` (upstream lines 34-56).
pub fn get_build_sha(short: usize) -> Option<String> {
    get_build_sha_at(&build_sha_file(), short)
}

/// Explicit-path form of [`get_build_sha`], the equivalent of the upstream
/// tests patching `_BUILD_SHA_FILE`. `short` keeps Python's keyword semantics:
/// `0` (falsy) and any negative width return the whole value.
pub fn get_build_sha_with(path: &Path, short: i64) -> Option<String> {
    let sha = read_sha(path)?;
    Some(truncate(&sha, short))
}

/// Explicit-path form of [`get_build_sha`].
pub fn get_build_sha_at(path: &Path, short: usize) -> Option<String> {
    let sha = read_sha(path)?;
    Some(truncate(&sha, short as i64))
}

fn read_sha(path: &Path) -> Option<String> {
    // `if not _BUILD_SHA_FILE.is_file(): return None` — a directory or any
    // other non-regular entry reports no build sha rather than raising.
    if !path.is_file() {
        return None;
    }
    let sha = std::fs::read_to_string(path).ok()?.trim().to_string();
    (!sha.is_empty()).then_some(sha)
}

/// `sha[:short] if short and short > 0 else sha`, sliced by code point like
/// Python. A zero (falsy) or negative width returns the whole value.
fn truncate(sha: &str, short: i64) -> String {
    if short <= 0 {
        return sha.to_string();
    }
    sha.chars().take(short as usize).collect()
}
