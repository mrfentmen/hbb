//! x64 GPU payload staging gates, ported from
//! `scripts/bundles/stage_x64_gpu.py` @ a6d60ed.
//!
//! Upstream stages the payload's GPU engines plus the floor builder's
//! bootstrap on native x64 Ubuntu 24.04 only. The PM calls themselves
//! (`pm.prepare_tools` / `verified_tools`) belong to the PM authority and
//! are not reimplemented here; this module owns the observable gates a
//! caller must pass before invoking them:
//! - [`x64_gpu_tools`] mirrors `_x64_gpu_tools`: keep bundle names whose
//!   `minimum_glibc` declares the `linux-x64` floor, preserving order, and
//!   fail when the selection is empty.
//! - [`check_host_gate`] mirrors the
//!   `(current_target(), ID, VERSION_ID) == ("linux-x64", "ubuntu", "24.04")`
//!   guard in `main`.
//! - [`validate_fresh_store`] mirrors the
//!   `store != store.resolve() or store.exists()` rejection for both
//!   job-local stores.
//! - [`require_bootstrap_python`] mirrors the `binary is None` guard after
//!   `verified_tools(["python"], ...)`, and [`bootstrap_env_line`]
//!   mirrors the `file_commands("GITHUB_ENV", {"X64_BOOTSTRAP_PYTHON": ...})`
//!   export including its newline/NUL rejection.
//!
//! DOCUMENTED DIVERGENCE: upstream resolves `Path.resolve()` (which follows
//! every symlink and requires the path to exist to fully normalize) while
//! this port rejects an existing store plus any symlink at the store path
//! itself via `symlink_metadata`. A nested symlinked parent is the
//! filesystem's concern, not a fresh-store proof, and is left to the caller.

use std::fmt;
use std::path::{Path, PathBuf};

/// PM target this staging script serves.
pub const X64_GPU_TARGET: &str = "linux-x64";
/// Expected `ID` from `platform.freedesktop_os_release()`.
pub const EXPECTED_OS_ID: &str = "ubuntu";
/// Expected `VERSION_ID` from `platform.freedesktop_os_release()`.
pub const EXPECTED_OS_VERSION: &str = "24.04";
/// Payload tool store relative to the checkout root.
pub const PAYLOAD_TOOLS_REL: &str = "apps/desktop/build/agent-payload/tools";
/// x64 bootstrap store relative to the checkout root.
pub const BOOTSTRAP_REL: &str = ".build/x64-bootstrap";
/// Environment key exported for the staged bootstrap interpreter.
pub const BOOTSTRAP_ENV_KEY: &str = "X64_BOOTSTRAP_PYTHON";

/// Failures with the exact upstream messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageX64GpuError {
    /// No bundle package declares a glibc floor above the builder.
    NoGpuTools,
    /// Host is not native x64 Ubuntu 24.04.
    WrongHost,
    /// A job-local store already exists or is a symlink.
    StoreNotFresh(PathBuf),
    /// PM staged no x64 bootstrap interpreter.
    NoBootstrapPython,
    /// GitHub file-command key or value carries `\r`, `\n`, or `\0`.
    InvalidFileCommand(String),
}

impl fmt::Display for StageX64GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoGpuTools => f.write_str(
                "no linux-x64 packages declare a glibc floor above the builder",
            ),
            Self::WrongHost => {
                f.write_str("GPU preparation requires native x64 Ubuntu 24.04")
            }
            Self::StoreNotFresh(store) => write!(
                f,
                "x64 preparation requires a fresh job-local store: {}",
                store.display()
            ),
            Self::NoBootstrapPython => {
                f.write_str("PM did not stage an x64 bootstrap interpreter")
            }
            Self::InvalidFileCommand(key) => {
                write!(f, "invalid GitHub file command: {key:?}")
            }
        }
    }
}

impl std::error::Error for StageX64GpuError {}

/// Keep bundle names with a `minimum_glibc` entry for `linux-x64`,
/// preserving input order. Mirrors `_x64_gpu_tools`.
pub fn x64_gpu_tools(
    bundle_names: &[&str],
    has_glibc_floor: impl Fn(&str) -> bool,
) -> Result<Vec<String>, StageX64GpuError> {
    let names: Vec<String> = bundle_names
        .iter()
        .filter(|name| has_glibc_floor(name))
        .map(|name| (*name).to_string())
        .collect();
    if names.is_empty() {
        return Err(StageX64GpuError::NoGpuTools);
    }
    Ok(names)
}

/// Accept only `(linux-x64, ubuntu, 24.04)`. Mirrors the `main` gate.
pub fn check_host_gate(
    target: &str,
    os_id: &str,
    os_version: &str,
) -> Result<(), StageX64GpuError> {
    if target == X64_GPU_TARGET && os_id == EXPECTED_OS_ID && os_version == EXPECTED_OS_VERSION
    {
        Ok(())
    } else {
        Err(StageX64GpuError::WrongHost)
    }
}

/// Reject a store that already exists or is itself a symlink.
/// Mirrors `store != store.resolve() or store.exists()`.
pub fn validate_fresh_store(store: &Path) -> Result<(), StageX64GpuError> {
    let is_link = std::fs::symlink_metadata(store)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false);
    if is_link || store.exists() {
        return Err(StageX64GpuError::StoreNotFresh(store.to_path_buf()));
    }
    Ok(())
}

/// Payload tool store under the checkout root. Mirrors `main`'s `root`.
pub fn payload_tool_store(cwd: &Path) -> PathBuf {
    cwd.join(PAYLOAD_TOOLS_REL)
}

/// x64 bootstrap store under the checkout root. Mirrors `main`'s `bootstrap`.
pub fn bootstrap_store(cwd: &Path) -> PathBuf {
    cwd.join(BOOTSTRAP_REL)
}

/// Require the staged bootstrap interpreter binary path.
pub fn require_bootstrap_python(
    binary: Option<&str>,
) -> Result<String, StageX64GpuError> {
    match binary {
        Some(path) if !path.is_empty() => Ok(path.to_string()),
        _ => Err(StageX64GpuError::NoBootstrapPython),
    }
}

/// Render one `KEY=value\n` GitHub file-command line, rejecting
/// carriage returns, newlines, and NUL bytes like `file_commands`.
pub fn github_env_line(key: &str, value: &str) -> Result<String, StageX64GpuError> {
    if key.chars().chain(value.chars()).any(|c| c == '\r' || c == '\n' || c == '\0') {
        return Err(StageX64GpuError::InvalidFileCommand(key.to_string()));
    }
    Ok(format!("{key}={value}\n"))
}

/// Render the `X64_BOOTSTRAP_PYTHON` export line for the staged interpreter.
pub fn bootstrap_env_line(python: &str) -> Result<String, StageX64GpuError> {
    github_env_line(BOOTSTRAP_ENV_KEY, python)
}
