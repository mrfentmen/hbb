//! Resolver protocols and the results of the two non-passive tiers.
//!
//! PARITY SCOPE: `hermes_platform/resolver/base.py` @ `a6d60ed` — `Effort`,
//! `Inspection`, `Probe`, `Resolver`, `Probeable` (whole module).
//!
//! Tier contract (upstream module docstring): `locate` reads file metadata
//! only. `inspect` may open files and call OS APIs in-process. `probe` is
//! fresh, never cached, and the only tier that may open a socket or spawn.
//! The one exception lives in `resolver/git.py` (bounded, cached
//! `xcode-select -p`).
//!
//! ## Seam mapping (Python -> Rust)
//!
//! - `Effort` (`Enum` of `"local"` / `"network"` / `"diagnostic"`) ->
//!   [`Effort`]; [`Effort::as_str`] returns the exact upstream spellings.
//! - `Inspection.ok` (property) -> [`Inspection::ok`] (method).
//! - `Probe.__bool__` (raises `TypeError`) has no counterpart: Rust has no
//!   implicit truthiness, so `if probe` does not compile. Read
//!   `.running` / `.answering` explicitly.
//! - `Resolver` / `Probeable` (`runtime_checkable` protocols) -> [`Resolver`]
//!   / [`Probeable`] traits (static dispatch; `probe` takes `deadline_s`
//!   explicitly, with [`DEFAULT_PROBE_DEADLINE_S`] mirroring the `3.0`
//!   default).
//! - `ctx: LookupContext | None = None` -> `Option<&LookupContext>` (`None`
//!   is ambient, matching `LookupContext::default()`).

use crate::resolver_core::{CheckState, LookupContext, Observation, Resolution};

/// What `probe` may do. `NETWORK` never implies subprocess; `DIAGNOSTIC`
/// alone may spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Local,
    Network,
    Diagnostic,
}

impl Effort {
    /// Upstream `Effort` value spellings (`"local"`, ...).
    pub fn as_str(&self) -> &'static str {
        match self {
            Effort::Local => "local",
            Effort::Network => "network",
            Effort::Diagnostic => "diagnostic",
        }
    }
}

/// Upstream `Probeable.probe` default: `deadline_s: float = 3.0`.
pub const DEFAULT_PROBE_DEADLINE_S: f64 = 3.0;

/// Non-passive file read result: detected version and signer state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspection {
    pub version: Observation<String>,
    pub signer: Observation<String>,
}

impl Inspection {
    /// True unless either side errored (`state != "error"` on both).
    pub fn ok(&self) -> bool {
        self.version.state != CheckState::Error && self.signer.state != CheckState::Error
    }
}

/// Fresh liveness result. Read `.running` / `.answering` explicitly; a
/// `Probe` itself is never a boolean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub running: Observation<bool>,
    pub answering: Observation<bool>,
    pub endpoint: Observation<String>,
}

/// Passive tier plus in-process inspection.
pub trait Resolver {
    fn name(&self) -> &str;
    fn locate(&self, ctx: Option<&LookupContext>) -> Resolution;
    fn inspect(&self, res: &Resolution, ctx: Option<&LookupContext>) -> Inspection;
}

/// Fresh, never-cached liveness tier over [`Resolver`].
pub trait Probeable: Resolver {
    fn probe(&self, res: &Resolution, effort: Effort, deadline_s: f64) -> Probe;
}
