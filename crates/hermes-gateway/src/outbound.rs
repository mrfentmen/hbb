//! PARITY: `gateway/outbound/__init__.py` @ a6d60ed (docstring-only facade).
//!
//! Upstream has no executable code: its only observable value is
//! `gateway.outbound.__doc__`, which names the three submodules that carry the
//! behavior (`send`, `senders`, `targets`). The verbatim text is published as
//! [`PACKAGE_DOC`] so the contract is compiled and testable in Rust.

/// `gateway.outbound.__doc__` @ a6d60ed, verbatim (RST backticks included).
pub const PACKAGE_DOC: &str = "Sending a message to a platform outside a running turn: ``hermes send`` and cron delivery.\n\n``send`` routes one message through the live gateway adapter or a standalone sender. ``senders`` holds the\nstandalone per-platform senders and the error and result helpers. ``targets`` parses and resolves\n``platform:chat_id[:thread]``.\n";
