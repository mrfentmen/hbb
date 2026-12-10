//! Cached facts about the machine running this process.
//!
//! PARITY SCOPE: `hermes_platform/host` @ `a6d60ed` — facts use hardware sources
//! without environment-variable input or subprocesses. This row ports
//! `hermes_platform/host/gpu_adapters.py`. Upstream's package `__init__.py`
//! exports only the facts module's session helpers, so there are no `__init__`
//! re-exports to mirror for this row.

pub mod gpu_adapters;
