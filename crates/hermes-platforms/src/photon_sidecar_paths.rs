//! Photon sidecar directory resolution (`plugins/platforms/photon/sidecar_paths.py`
//! @ `a6d60ed`).
//!
//! A read-only plugin tree cannot host an `npm` install. The resolver runs the sidecar in place
//! when its tree is writable or when baked `node_modules` are current, and otherwise mirrors the
//! source files into `$HERMES_HOME/photon/sidecar`, leaving that mirror's `node_modules` alone.
//!
//! Divergences: upstream reads `PHOTON_SIDECAR_DIR`/`HERMES_HOME` from the process environment and
//! uses the module's own directory as the source; here the caller passes the override, home, and
//! source path, and supplies the writability probe. Node deps are copied byte-for-byte but not
//! metadata-preserving like `shutil.copy2`. Resolution is never done at import time; callers can
//! hold a [`SidecarResolver`] to get the upstream resolve-once behavior.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Files mirrored from the source tree; `node_modules` is baked on managed images or installed
/// inside the mirror.
pub const MIRROR_FILES: [&str; 7] = [
    "index.mjs",
    "package.json",
    "package-lock.json",
    "patch-spectrum-mixed-attachments.mjs",
    "send-format.mjs",
    "stream-staleness.mjs",
    ".npmrc",
];

const WRITE_PROBE: &str = ".hermes-write-probe";
const NPM_ERROR_LOG: &str = ".photon-npm-error.log";

/// Upstream `_is_in_sealed_bundle`: a bundled desktop payload is user-writable on macOS but must
/// not be touched. A `.git` directory anywhere in the chain means a normal source checkout.
pub fn is_in_sealed_bundle(path: &Path) -> bool {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    for candidate in resolved.ancestors() {
        if candidate.join(".git").exists() {
            return false;
        }
        let stamp = candidate.join("install-stamp.json");
        if stamp.is_file() {
            let raw = match fs::read_to_string(&stamp) {
                Ok(raw) => raw,
                Err(_) => return false,
            };
            let data: Value = match serde_json::from_str(raw.trim_start_matches('\u{feff}')) {
                Ok(data) => data,
                Err(_) => return false,
            };
            return data.get("payload").and_then(Value::as_str) == Some("bundled");
        }
    }
    false
}

/// Upstream `sealed_bundle_deps_missing`: the gateway's refusal text when deps are absent inside a
/// sealed bundle whose mirror failed.
pub fn sealed_bundle_deps_missing(sidecar_dir: &Path) -> String {
    format!(
        "Photon sidecar deps are not installed, and {} is inside the desktop app, which must not be written to. Copying the sidecar to HERMES_HOME/photon/sidecar failed (see the [photon] warning in the log); make HERMES_HOME writable and retry.",
        sidecar_dir.display()
    )
}

/// Upstream `dir_writable`: a create-then-delete probe, not a permission stat. Sealed bundles are
/// refused before the probe so nothing is written inside the app.
pub fn dir_writable(path: &Path) -> bool {
    if is_in_sealed_bundle(path) {
        return false;
    }
    let probe = path.join(WRITE_PROBE);
    if fs::write(&probe, "").is_err() {
        return false;
    }
    fs::remove_file(&probe).is_ok()
}

/// Upstream `_lock_newer_than_install`: the same drift signal `npm ci` uses. Any stat failure
/// means "not newer" so a strange filesystem never blocks start.
pub fn lock_newer_than_install(sidecar_dir: &Path) -> bool {
    let lock = sidecar_dir.join("package-lock.json");
    let marker = sidecar_dir.join("node_modules").join(".package-lock.json");
    match (fs::metadata(lock), fs::metadata(marker)) {
        (Ok(lock), Ok(marker)) => lock
            .modified()
            .ok()
            .zip(marker.modified().ok())
            .is_some_and(|(lock_time, marker_time)| lock_time > marker_time),
        _ => false,
    }
}

fn same_contents(a: &Path, b: &Path) -> bool {
    match (fs::read(a), fs::read(b)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// Inputs the upstream resolver reads from process globals and the environment.
#[derive(Debug, Clone)]
pub struct ResolveOptions<'a> {
    /// `PHOTON_SIDECAR_DIR` — returned as-is when set.
    pub override_dir: Option<&'a Path>,
    /// `HERMES_HOME`, used only when a mirror is needed.
    pub hermes_home: &'a Path,
    /// Upstream `_dir_writable`; the real implementation is [`dir_writable`].
    pub writable: Option<fn(&Path) -> bool>,
}

/// Upstream `resolve_sidecar_dir`: override, writable in place, baked fresh deps in place, else a
/// content-refreshed mirror. A failed mirror falls back to the read-only source.
pub fn resolve_sidecar_dir(source: &Path, options: &ResolveOptions<'_>) -> PathBuf {
    if let Some(override_dir) = options.override_dir {
        return override_dir.to_path_buf();
    }
    let writable = options.writable.unwrap_or(dir_writable);
    if writable(source) {
        return source.to_path_buf();
    }
    if source.join("node_modules").exists() && !lock_newer_than_install(source) {
        return source.to_path_buf();
    }
    let mirror = options.hermes_home.join("photon").join("sidecar");
    if mirror_tree(source, &mirror).is_err() {
        return source.to_path_buf();
    }
    mirror
}

fn mirror_tree(source: &Path, mirror: &Path) -> std::io::Result<()> {
    fs::create_dir_all(mirror)?;
    for name in MIRROR_FILES {
        let src = source.join(name);
        let dst = mirror.join(name);
        if src.exists() && (!dst.exists() || !same_contents(&src, &dst)) {
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// Upstream `_sidecar_dir`/`_npm_error_log` pair: resolution happens on first use and is cached;
/// the npm-failure log lives beside the chosen sidecar unless explicitly overridden.
pub struct SidecarResolver {
    dir: OnceLock<PathBuf>,
    npm_error_log: OnceLock<PathBuf>,
}

impl SidecarResolver {
    pub fn new() -> Self {
        Self {
            dir: OnceLock::new(),
            npm_error_log: OnceLock::new(),
        }
    }

    pub fn sidecar_dir(&self, resolve: impl FnOnce() -> PathBuf) -> &Path {
        self.dir.get_or_init(resolve)
    }

    pub fn npm_error_log(&self, override_log: Option<PathBuf>) -> PathBuf {
        if let Some(log) = override_log {
            return log;
        }
        self.npm_error_log
            .get_or_init(|| {
                self.dir
                    .get()
                    .map(|dir| dir.join(NPM_ERROR_LOG))
                    .unwrap_or_else(|| PathBuf::from(NPM_ERROR_LOG))
            })
            .clone()
    }
}

impl Default for SidecarResolver {
    fn default() -> Self {
        Self::new()
    }
}
