//! `hermes_platform.host` — machine and OS-account facts.
//!
//! PARITY: `hermes_platform/host/` @ `a6d60ed`. The `host.*` inventory rows
//! land here; `products` is the NVIDIA platform recognition row. The sibling
//! rows (`facts`, `darwin_pci`, `gpu_adapters`, `runtime`, `summary`) are
//! separate inventory keys with their own lanes.

pub mod products;

pub use products::{
    classify_nvidia_platform, is_nvidia_n1x_pci_id, nvidia_platform, NvidiaPlatform,
    NvidiaPlatformInput,
};
