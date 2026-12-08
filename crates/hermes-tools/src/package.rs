//! Rust namespace for `tools/__init__.py` @ `a6d60ed`.
//!
//! The Python package is deliberately side-effect free: importing `tools`
//! must not load the tool stack while `hermes_cli.config` is still
//! initializing. Rust module loading has no side effects, so the facade
//! stays a module with one helper. The helper takes the terminal
//! requirements probe explicitly; Python resolves
//! `.terminal_tool.check_terminal_requirements` lazily at call time. This
//! keeps the same late binding without a load-time tool dependency.

use crate::registry::CheckFn;

/// `__all__` of the Python facade: the package exports only this name.
pub const ALL: &[&str] = &["check_file_requirements"];

/// File tools only require terminal backend availability.
///
/// `terminal` is the terminal tool's `check_fn`, passed by the caller at
/// call time. No tool is registered and no schema is built here.
pub fn check_file_requirements(terminal: &dyn CheckFn) -> bool {
    terminal.check()
}
