//! PARITY: `agent/completion_notices/__init__.py` @ a6d60ed (docstring-only facade).
//!
//! Upstream has no executable code: its only observable value is
//! `agent.completion_notices.__doc__`, which names the two modules that carry
//! the behavior (`rendering`, `awaiting`). The verbatim text is published as
//! [`PACKAGE_DOC`] so the contract is compiled and testable in Rust. Those
//! behavior modules are separate ledger rows; no stand-ins live here.

/// `agent.completion_notices.__doc__` @ a6d60ed, verbatim.
pub const PACKAGE_DOC: &str = "Notices a background process or a background delegation produces for the agent that started it.\n\n- ``rendering``: the text of each completion-queue event as the CLI, the gateway and the TUI hand it to the model.\n- ``awaiting``: whether a background process still has a notice on its way to its owner.\n";
