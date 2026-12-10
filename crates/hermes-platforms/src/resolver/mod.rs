//! Resource resolution: where a tool or application is, and what state it is
//! in.
//!
//! PARITY SCOPE: `hermes_platform/resolver/__init__.py` @ `a6d60ed`. Upstream
//! re-exports `base`/`core`/`git`/`windows_system` symbols and keeps
//! `known_dirs` importable as `hermes_platform.resolver.known_dirs`; the
//! remaining rows land here as sibling modules as they are ported.

pub mod availability;
pub mod base;
pub mod known_dirs;
pub mod windows_system;

pub use base::{Effort, Inspection, Probe, Probeable, Resolver};
pub use windows_system::system_tool;
