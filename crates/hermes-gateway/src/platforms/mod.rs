//! Platform adapters for messaging integrations (receive, send, auth, media).
//!
//! PARITY: `gateway/platforms/__init__.py` @ a6d60ed (whole module, 6 LOC).
//! Upstream re-exports `BasePlatformAdapter` and `SendResult` from `base` and
//! `MessageEvent` from `event`, then declares `__all__`. No Rust `base` or
//! `event` types exist yet, so the portable observable surface is the public
//! name list. Concrete types land with their own ledger rows; no stand-ins
//! live here.

/// Public names of the package, in upstream `__all__` order.
pub const __ALL__: [&str; 3] = ["BasePlatformAdapter", "MessageEvent", "SendResult"];
