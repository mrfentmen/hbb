//! Resolver rows ported from `hermes_platform/resolver/`.
//!
//! Current row: `git` — usable-git resolution that refuses macOS's
//! uninstalled `/usr/bin/git` CLT stub (`resolver/git.py` @ `a6d60ed`). The
//! `resolver/core.py` lookup types are re-implemented inside `git` exactly as
//! far as that module observes them; the `core` row stays with its own lane.

pub mod git;

pub use git::*;
