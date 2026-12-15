//! Rust port of the upstream `gateway/platforms/` package.
//!
//! Each upstream module gets its own file here, exactly like `qqbot/`, `relay/`
//! and `server/` map their upstream packages. Ports so far:
//!
//! - [`base`] — `gateway/platforms/base.py` (the base platform adapter module).

pub mod base;
