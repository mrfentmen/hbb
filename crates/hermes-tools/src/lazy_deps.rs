//! Retired dependency-install shims, ported from `tools/lazy_deps.py` @ a6d60ed.
//!
//! PARITY: the whole upstream module is two functions that never succeed.
//! `ensure` always raises `ImportError`; `install_specs` hands off to the
//! takeover child only from a historical updater call stack and otherwise
//! raises `ImportError`. Nothing here installs anything. New code must not
//! use these.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - The historical-updater stack walk (`in_historical_update`, sentinel
//!   local `_hermes_current_updater_frame`) cannot exist in Rust. Callers
//!   pass `in_historical_update` explicitly; live Rust code always passes
//!   `false`. The takeover child itself belongs to the future
//!   `hermes_cli._old_updater` port, which owns the handoff behind
//!   [`LazyDepsError::StopForRelaunch`].
//! - Upstream `stop_for_relaunch` raises `SystemExit`; here that path is the
//!   typed [`LazyDepsError::StopForRelaunch`] error, never a process exit.
//! - `specs: list[str] | tuple[str, ...]` maps to a string slice (both
//!   sequence shapes land on one slice type); `constraints: list | None`
//!   (never inspected upstream) maps to `Option<&[String]>` and is likewise
//!   ignored. Defaults are [`DEFAULT_INSTALL_TIMEOUT_SECS`] (`timeout=300`)
//!   with `constraints=None`, `dry_run=false`.

/// Hook name passed to `stop_historical_updater` upstream.
/// Mirrors the `"tools.lazy_deps.install_specs"` literal in
/// `install_specs`, which is what the retired-shims manifest and the
/// takeover walk match on.
pub const INSTALL_SPECS_HOOK: &str = "tools.lazy_deps.install_specs";

/// Default `timeout` for `install_specs` (upstream `timeout: int = 300`,
/// seconds). Carried explicitly because Rust has no default arguments.
pub const DEFAULT_INSTALL_TIMEOUT_SECS: u64 = 300;

/// The two `ImportError` texts plus the handoff signal. Upstream raises
/// `ImportError` in both failure paths and `SystemExit` on handoff; the
/// `Display` strings here are the exact exception messages.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LazyDepsError {
    /// `ensure` failure: dependencies unknown to the old updater.
    #[error("Dependencies are unknown to this old updater. Please relaunch Hermes.")]
    DependencyUnknown,
    /// Live-code `install_specs` failure: retired hook outside an update.
    #[error("{hook} is a retired updater hook; it does nothing outside a running update.")]
    RetiredHook { hook: String },
    /// Historical-updater `install_specs` path: stop for relaunch so the
    /// takeover child (future `hermes_cli._old_updater` port) can run.
    #[error("historical updater handoff: stop for relaunch")]
    StopForRelaunch,
}

/// Render the retired-hook `ImportError` text for `hook`, exactly as
/// `stop_historical_updater` raises it.
pub fn retired_hook_message(hook: &str) -> String {
    format!("{hook} is a retired updater hook; it does nothing outside a running update.")
}

/// Shim to suppress old updater work until relaunch. Never claims readiness:
/// always fails with the dependency-unavailable error. `feature` and
/// `prompt` are accepted and ignored, exactly as upstream ignores them.
pub fn ensure(_feature: &str, _prompt: bool) -> Result<!, LazyDepsError> {
    Err(LazyDepsError::DependencyUnknown)
}

/// Retired installer entrypoint. Plugins still call this shape during normal
/// agent construction, so the arguments (`timeout_secs`, `constraints`,
/// `dry_run`) are accepted and ignored — historical updaters also passed
/// `constraints`/`dry_run`. Only an actual updater context may transfer
/// control: `in_historical_update == true` reports the handoff
/// ([`LazyDepsError::StopForRelaunch`]) instead of exiting; every other
/// caller gets the catchable [`LazyDepsError::RetiredHook`], and no child is
/// ever spawned here.
pub fn install_specs<S: AsRef<str>>(
    _specs: &[S],
    _timeout_secs: u64,
    _constraints: Option<&[String]>,
    _dry_run: bool,
    in_historical_update: bool,
) -> Result<!, LazyDepsError> {
    if in_historical_update {
        return Err(LazyDepsError::StopForRelaunch);
    }
    Err(LazyDepsError::RetiredHook {
        hook: INSTALL_SPECS_HOOK.to_string(),
    })
}
