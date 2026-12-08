//! Retired lazy-dependency shims — 1:1 port of `tools/lazy_deps.py` @ a6d60ed.
//!
//! Upstream is a frozen compatibility surface: both entrypoints are `NoReturn`
//! and fail. There is no install path to port. [`ensure`] always fails with the
//! relaunch ImportError; [`install_specs`] reaches
//! `_old_updater.stop_historical_updater`, which returns ImportError for every
//! live caller, including the runtime lookalikes pinned in
//! tests/tools/test_lazy_deps_runtime.py.
//!
//! DIVERGENCE: `stop_historical_updater` also calls `stop_for_relaunch()` when a
//! historical updater frame (or its unwind state) is present. Rust has no
//! Python updater or frame stack, so that takeover branch does not exist here;
//! the reachable behavior — the ImportError — is preserved verbatim.
//!
//! Python keyword-only defaults (`prompt=True`, `timeout=300`,
//! `constraints=None`, `dry_run=False`) are explicit parameters in Rust. All
//! historical arguments are accepted and ignored, as upstream does.

/// Error returned by both retired shims (Python `ImportError`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LazyDepsError {
    /// `ensure(...)` failure asking for a relaunch.
    Relaunch,
    /// `install_specs(...)` retired-hook failure.
    RetiredHook,
}

/// Exact upstream `ensure` ImportError text.
pub const ENSURE_IMPORT_ERROR: &str =
    "Dependencies are unknown to this old updater. Please relaunch Hermes.";

/// Exact upstream error text for the `install_specs` retired hook.
pub const RETIRED_INSTALL_SPECS: &str = concat!(
    "tools.lazy_deps.install_specs is a retired updater hook; ",
    "it does nothing outside a running update."
);

impl LazyDepsError {
    /// Upstream exception message.
    pub fn message(self) -> &'static str {
        match self {
            Self::Relaunch => ENSURE_IMPORT_ERROR,
            Self::RetiredHook => RETIRED_INSTALL_SPECS,
        }
    }
}

impl std::fmt::Display for LazyDepsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for LazyDepsError {}

/// Retired `tools.lazy_deps.ensure(feature, *, prompt=True)`.
///
/// Always fails; `feature` and `prompt` are accepted for call compatibility.
pub fn ensure(_feature: &str, _prompt: bool) -> Result<(), LazyDepsError> {
    Err(LazyDepsError::Relaunch)
}

/// Retired `install_specs(specs, *, timeout=300, constraints=None, dry_run=False)`.
///
/// Always fails; historical kwargs are accepted for call compatibility.
pub fn install_specs(
    _specs: &[String],
    _timeout: u64,
    _constraints: Option<&[String]>,
    _dry_run: bool,
) -> Result<(), LazyDepsError> {
    Err(LazyDepsError::RetiredHook)
}
