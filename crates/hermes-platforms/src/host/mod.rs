//! Port of `hermes_platform/host/` @ `a6d60ed`: host environment probes.

pub mod runtime;

pub use runtime::{is_container, is_termux, is_wsl, RuntimeInput};
