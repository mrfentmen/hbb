//! Icon-build interpreter environment, ported from
//! `scripts/build/icon_environment.py` @ a6d60ed (24 LOC).
//!
//! Upstream prepares an interpreter that renders icons on the locked runtime
//! dependencies alone: it resolves `source`/`out` (and `cache` when given)
//! and delegates to `pm.build_environment` with `no_install_project=True`
//! and `explicit=True`, keeping every other `pm` default.
//!
//! PORT SEAM (documented, not a mock): `pm.build_environment` has no Rust
//! counterpart in this lane's owned paths, so the call is a typed
//! [`BuildEnvironmentRequest`] driven through the [`BuildEnvironmentExecutor`]
//! seam. The executor owns the real `pm` invocation; this module only builds
//! the exact request. Production code here never reports success itself —
//! the returned interpreter path always comes from the executor.
//!
//! Path resolution mirrors `Path.resolve(strict=False)`: relative inputs are
//! anchored at the current directory and `.`/`..` are normalized lexically
//! with no I/O, so a not-yet-existing `out` still resolves (upstream
//! `build_environment` refuses an existing destination). Symlink ancestors
//! are not resolved here; the executor resolves them when it builds.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// Resolved `prepare_icon_environment` inputs: absolute, lexically clean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconEnvironmentPaths {
    pub source: PathBuf,
    pub out: PathBuf,
    pub cache: Option<PathBuf>,
}

/// Typed `pm.build_environment` call. Defaults mirror
/// `pm/client.py::build_environment` @ a6d60ed; the icon environment pins
/// `no_install_project` and `explicit`, everything else stays default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildEnvironmentRequest {
    pub source: PathBuf,
    pub out: PathBuf,
    pub python: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    pub env: Option<BTreeMap<String, String>>,
    pub extras: Vec<String>,
    pub groups: Vec<String>,
    pub all_extras: bool,
    pub no_install_project: bool,
    pub frozen: bool,
    pub sealed: bool,
    pub offline: bool,
    pub explicit: bool,
    pub timeout_secs: u64,
}

/// Failure from path resolution or the executor's real `pm` invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconEnvironmentError {
    /// The current directory (relative-path anchor) was unavailable.
    ResolveFailed(String),
    /// The executor's `pm.build_environment` call failed; carries the
    /// upstream message (`InstallError`, `FileExistsError`, `OSError`).
    BuildFailed(String),
}

impl std::fmt::Display for IconEnvironmentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ResolveFailed(msg) | Self::BuildFailed(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for IconEnvironmentError {}

/// Owns the real `pm.build_environment` invocation. Implemented by the
/// `pm`-tail port (or a test double under `tests/`).
pub trait BuildEnvironmentExecutor: Send + Sync {
    fn build_environment(
        &self,
        request: &BuildEnvironmentRequest,
    ) -> Result<PathBuf, IconEnvironmentError>;
}

/// `Path.resolve(strict=False)`: absolutize, then normalize `.`/`..`
/// lexically with no I/O.
fn resolve_like_python(path: &Path, cwd: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let mut out = PathBuf::new();
    for comp in absolute.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            _ => out.push(comp.as_os_str()),
        }
    }
    out
}

/// Resolve `source`/`out` (and `cache` when given) to absolute paths.
pub fn resolve_icon_paths(
    source: &Path,
    out: &Path,
    cache: Option<&Path>,
) -> Result<IconEnvironmentPaths, IconEnvironmentError> {
    let cwd = std::env::current_dir()
        .map_err(|e| IconEnvironmentError::ResolveFailed(format!("current directory: {e}")))?;
    Ok(IconEnvironmentPaths {
        source: resolve_like_python(source, &cwd),
        out: resolve_like_python(out, &cwd),
        cache: cache.map(|c| resolve_like_python(c, &cwd)),
    })
}

/// Build the exact `pm.build_environment` request for resolved paths:
/// `no_install_project` + `explicit`, every other `pm` default kept.
pub fn icon_build_request(paths: &IconEnvironmentPaths) -> BuildEnvironmentRequest {
    BuildEnvironmentRequest {
        source: paths.source.clone(),
        out: paths.out.clone(),
        python: None,
        cache: paths.cache.clone(),
        env: None,
        extras: Vec::new(),
        groups: Vec::new(),
        all_extras: false,
        no_install_project: true,
        frozen: true,
        sealed: false,
        offline: false,
        explicit: true,
        timeout_secs: 1800,
    }
}

/// Upstream `prepare_icon_environment`: resolve inputs, delegate to `pm`.
pub fn prepare_icon_environment(
    executor: &dyn BuildEnvironmentExecutor,
    source: &Path,
    out: &Path,
    cache: Option<&Path>,
) -> Result<PathBuf, IconEnvironmentError> {
    let paths = resolve_icon_paths(source, out, cache)?;
    executor.build_environment(&icon_build_request(&paths))
}
