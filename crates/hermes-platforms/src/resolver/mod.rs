//! Resource resolution: where a tool or application is, and what state it is
//! in.
//!
//! PARITY SCOPE: `hermes_platform/resolver/__init__.py` @ `a6d60ed`. Upstream
//! re-exports `base`/`core`/`git`/`windows_system` symbols and keeps
//! `known_dirs` importable as `hermes_platform.resolver.known_dirs`; the
//! remaining rows land here as sibling modules as they are ported.
//! `availability` is ported here; `app`, `base`, `core`, `git` and
//! `windows_system` are separate rows.

pub mod availability;
pub mod known_dirs;
