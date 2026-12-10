//! `hermes_platform/resolver/__init__.py` port: the resolver package root.
//!
//! This branch ports the `core` row only; the other rows (`base`, `git`,
//! `windows_system`, `known_dirs`) belong to separate lanes and are absent
//! here. Upstream's `ABSENT` sentinel is the `LookupPath::Absent` variant;
//! the `Kind = Literal[...]` alias is the `Kind` enum.

pub mod core;

pub use core::{
    locate_command, Candidate, CheckState, Kind, LookupContext, LookupPath, Observation, Resolution,
};
