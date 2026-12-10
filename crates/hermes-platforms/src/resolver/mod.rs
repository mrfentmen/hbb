//! Resource resolution: where a tool or application is, and what state it is in.
//!
//! PARITY SCOPE: `hermes_platform/resolver/` @ `a6d60ed` — rows land here as
//! they are ported. Currently: [`windows_system`] (`system_tool`).

pub mod windows_system;

pub use windows_system::system_tool;
