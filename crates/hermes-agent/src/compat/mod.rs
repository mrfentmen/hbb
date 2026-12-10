//! Rust home for `hermes_agent.compat.*` parity ports.
//!
//! PARITY: `hermes_agent/compat/` @ a6d60ed. The package's own `__init__.py`
//! is a separate inventory key owned by its lane.

pub mod loaded_modules;

pub use loaded_modules::rebind_loaded_modules;
