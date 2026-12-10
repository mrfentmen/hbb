//! Resource resolution: where a tool or application is, and what state it is in.
//!
//! PARITY SCOPE: `hermes_platform/resolver/__init__.py` @ `a6d60ed`, landed one
//! module at a time. `base` is ported here. The `resolver.core` result types that
//! `base.py` imports are re-declared minimally inside `base` (see its seam note)
//! until the `resolver.core` row merges; `known_dirs`, `app`, `availability`,
//! `git`, and `windows_system` are their own rows.

pub mod base;

pub use base::{Effort, Inspection, Probe, Probeable, Resolver};
