//! Old module names keep importing after a module moves.
//!
//! PARITY: `hermes_agent/compat/__init__.py` @ a6d60ed (module docstring).
//! The package's only current content is [`finder`]; the package `__init__`'s
//! `install()` (the `hermes_agent.compat.__init__` inventory key) needs a
//! `sys.meta_path` analog and is a separate port.

pub mod finder;
