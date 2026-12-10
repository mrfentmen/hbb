//! Host facts for the current machine.
//!
//! PARITY: `hermes_platform/host/` @ a6d60ed. The `host.*` inventory rows land
//! here; `facts` is the OS/architecture/CPU/memory/GPU fact module. The sibling
//! rows (`darwin_pci`, `gpu_adapters`, `products`, `runtime`, `summary`) are
//! separate inventory keys with their own lanes.

pub mod facts;

pub use facts::{
    classify_gpu_vendors, clear_caches, cpu_model, cpu_vendor, gpu_class, has_interface_address,
    interactive_session, native_arch, normalize_arch, nvidia_gpus, nvidia_gpus_from_adapters,
    os_family, parse_cpuinfo, parse_cpuinfo_vendor, parse_meminfo_total, parse_nvidia_gpu_model,
    parse_windows_display_adapters, process_arch, ram_total_bytes, windows_native_arch,
    windows_session_id, HasInterfaceAddressError, IMAGE_FILE_MACHINE, NvidiaGpu,
};
