//! Resource resolution: where a tool or application is, and what state it is in.
//!
//! PARITY SCOPE: `hermes_platform/resolver/` @ `a6d60ed`. This subtree carries the resolver
//! rows; `availability` is ported here. `app`, `base`, `core`, `git`, `known_dirs` and
//! `windows_system` are separate rows.

pub mod availability;
