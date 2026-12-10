//! NVIDIA platform recognition derived from host facts.
//!
//! PARITY: `hermes_platform/host/products.py` @ `a6d60ed` — 1:1 observable
//! behavior. Recognition uses OS-reported CPU, GPU or PCI identity without
//! environment-variable input.
//!
//! ## Intentional divergences (the port's seams)
//!
//! - `hermes_platform.host.facts` is a separate ledger row with its own lane,
//!   so [`nvidia_platform`] receives the measured facts as
//!   [`NvidiaPlatformInput`] (one field per upstream `facts` call) instead of
//!   reading them itself, and [`classify_nvidia_platform`] takes each GPU as a
//!   `(name, pci_id)` pair in `facts.NvidiaGpu` field order. This is the
//!   dependency-safe port seam this repo already uses (cf.
//!   `host::summary::SummaryInput`). When the facts row lands, callers pass
//!   `facts::os_family()` … `facts::nvidia_gpus()` unchanged; the
//!   classification rules themselves are ported 1:1.
//! - Python's unbounded `int` becomes `u64` for PCI ids — the width the facts
//!   row uses for NVML-packed ids.
//! - Upstream's `Literal["rtx_spark", "dgx_spark", "discrete"]` becomes
//!   [`NvidiaPlatform`], serializing to the exact upstream strings.
//! - Upstream's test for the zero-arg `nvidia_platform()` asserts only that
//!   the answer is one of the four possible values after monkeypatched fact
//!   reads; the fact reads are the `host.facts` row and every classification
//!   branch is pinned by the parity tests below, so that tautology has no
//!   port-side counterpart.

use serde::Serialize;

/// The NVIDIA platform the supplied host facts describe (`NvidiaPlatform`
/// upstream).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NvidiaPlatform {
    RtxSpark,
    DgxSpark,
    Discrete,
}

const RTX_SPARK_CPU_MARKER: &str = "N1X";
const DGX_SPARK_MARKERS: [&str; 2] = ["GB10", "DGX SPARK"];

/// Recognize N1X; NVML packs device above the 16-bit vendor ID.
pub fn is_nvidia_n1x_pci_id(pci_id: u64) -> bool {
    (pci_id & 0xFFFF) == 0x10DE && (0x2E00..=0x2E3F).contains(&(pci_id >> 16))
}

/// The measured host facts [`nvidia_platform`] classifies: one field per
/// upstream source, in the shape the source returns. Tests inject values
/// exactly like upstream's fixtures do.
pub struct NvidiaPlatformInput<'a> {
    pub os_family: &'a str,
    pub native_arch: &'a str,
    pub cpu_model: &'a str,
    pub gpu_class: &'a str,
    pub nvidia_gpus: &'a [(String, Option<u64>)],
}

/// The NVIDIA platform of this host; [`classify_nvidia_platform`] holds the
/// rules.
///
/// Upstream reads only cached host facts (registry, sysfs, procfs, sysctl):
/// no subprocess, no driver library, no network. Those reads are the
/// `host.facts` row; here the measured values arrive via the input.
pub fn nvidia_platform(input: &NvidiaPlatformInput<'_>) -> Option<NvidiaPlatform> {
    classify_nvidia_platform(
        input.os_family,
        input.native_arch,
        input.cpu_model,
        input.gpu_class,
        input.nvidia_gpus,
    )
}

/// Return the NVIDIA platform the supplied host facts describe, or `None`
/// without an NVIDIA GPU.
///
/// - `rtx_spark`: Windows on arm64 whose CPU name carries the N1X marker or
///   whose GPU is in [`is_nvidia_n1x_pci_id`]'s range, the same range the
///   local catalog's measured row uses.
/// - `dgx_spark`: Linux on arm64 whose NVIDIA driver names a GB10 GPU, or
///   whose CPU or device-tree model names GB10 or DGX Spark. Other arm64
///   NVIDIA servers are `discrete`.
/// - `discrete`: any other host with an NVIDIA GPU.
pub fn classify_nvidia_platform(
    os_family: &str,
    native_arch: &str,
    cpu_model: &str,
    gpu_class: &str,
    nvidia_gpus: &[(String, Option<u64>)],
) -> Option<NvidiaPlatform> {
    let cpu = cpu_model.replace('_', " ").to_uppercase();
    if native_arch == "arm64" && os_family == "win32" {
        let n1x_gpu = nvidia_gpus
            .iter()
            .any(|(_, pci_id)| pci_id.is_some_and(is_nvidia_n1x_pci_id));
        if n1x_gpu || cpu.contains(RTX_SPARK_CPU_MARKER) {
            return Some(NvidiaPlatform::RtxSpark);
        }
    }
    if native_arch == "arm64" && os_family.starts_with("linux") {
        let names = nvidia_gpus
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(" ")
            .to_uppercase();
        if DGX_SPARK_MARKERS
            .iter()
            .any(|marker| names.contains(*marker) || cpu.contains(*marker))
        {
            return Some(NvidiaPlatform::DgxSpark);
        }
    }
    if gpu_class == "nvidia" {
        Some(NvidiaPlatform::Discrete)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(name, pci_id)` in `facts.NvidiaGpu` field order.
    fn gpu(name: &str, pci_id: Option<u64>) -> (String, Option<u64>) {
        (name.to_string(), pci_id)
    }

    // Values measured on an NVIDIA N1X laptop (upstream test_products.py):
    // the registry CPU name and its display-class rows.
    const N1X_CPU: &str = "NVIDIA RTX Spark N1X (5120-core GPU, 18-core CPU)";

    // `facts.nvidia_gpus_from_adapters(facts.parse_windows_display_adapters(
    // _N1X_DISPLAY_ROWS))`: the two 10de PCI rows (devices 0x2e03, 0x2e06)
    // survive; the acpi NPU row and the virtual remote-display row drop out.
    fn n1x_gpus() -> Vec<(String, Option<u64>)> {
        vec![
            gpu(
                "NVIDIA RTX Spark N1X (6144-core Blackwell RTX GPU)",
                Some(0x2E03_10DE),
            ),
            gpu(
                "NVIDIA RTX Spark N1X (5120-core Blackwell RTX GPU)",
                Some(0x2E06_10DE),
            ),
        ]
    }

    fn other_nvidia_gpu() -> Vec<(String, Option<u64>)> {
        vec![gpu("NVIDIA GeForce RTX 4090", Some(0x2684_10DE))]
    }

    fn gb10() -> Vec<(String, Option<u64>)> {
        // `facts.parse_nvidia_gpu_model` on the measured information file:
        // "Model: \t\t NVIDIA GB10".
        vec![gpu("NVIDIA GB10", None)]
    }

    // Upstream's parametrize table, in its order.
    #[test]
    fn nvidia_platform_from_host_facts() {
        assert_eq!(
            classify_nvidia_platform("darwin", "arm64", "Apple M3 Max", "apple_silicon", &[]),
            None
        );
        assert_eq!(
            classify_nvidia_platform(
                "win32",
                "amd64",
                "AMD Ryzen 9 7950X",
                "nvidia",
                &other_nvidia_gpu()
            ),
            Some(NvidiaPlatform::Discrete)
        );
        assert_eq!(
            classify_nvidia_platform("win32", "arm64", N1X_CPU, "nvidia", &n1x_gpus()),
            Some(NvidiaPlatform::RtxSpark)
        );
        assert_eq!(
            classify_nvidia_platform("win32", "arm64", "NVIDIA ARM CPU", "nvidia", &n1x_gpus()),
            Some(NvidiaPlatform::RtxSpark)
        );
        assert_eq!(
            classify_nvidia_platform("win32", "arm64", N1X_CPU, "unknown", &[]),
            Some(NvidiaPlatform::RtxSpark)
        );
        assert_eq!(
            classify_nvidia_platform(
                "win32",
                "arm64",
                "Snapdragon X Elite",
                "nvidia",
                &other_nvidia_gpu()
            ),
            Some(NvidiaPlatform::Discrete)
        );
        assert_eq!(
            classify_nvidia_platform("win32", "arm64", "Snapdragon X Elite", "none", &[]),
            None
        );
        assert_eq!(
            classify_nvidia_platform("linux", "arm64", "", "nvidia", &gb10()),
            Some(NvidiaPlatform::DgxSpark)
        );
        assert_eq!(
            classify_nvidia_platform("linux", "arm64", "NVIDIA DGX Spark", "nvidia", &[]),
            Some(NvidiaPlatform::DgxSpark)
        );
        let gh200 = vec![gpu("NVIDIA GH200 480GB", None)];
        assert_eq!(
            classify_nvidia_platform("linux", "arm64", "", "nvidia", &gh200),
            Some(NvidiaPlatform::Discrete)
        );
        assert_eq!(
            classify_nvidia_platform(
                "linux",
                "amd64",
                "Intel Xeon",
                "nvidia",
                &other_nvidia_gpu()
            ),
            Some(NvidiaPlatform::Discrete)
        );
        assert_eq!(
            classify_nvidia_platform("linux", "amd64", "Intel Xeon", "none", &[]),
            None
        );
    }

    #[test]
    fn classification_rules_derived_from_the_module() {
        // cpu_model.replace("_", " ") feeds the markers.
        assert_eq!(
            classify_nvidia_platform("linux", "arm64", "NVIDIA_DGX_SPARK", "nvidia", &[]),
            Some(NvidiaPlatform::DgxSpark)
        );
        // The N1X GPU range decides before gpu_class: an early rtx_spark.
        assert_eq!(
            classify_nvidia_platform("win32", "arm64", "Snapdragon X Elite", "none", &n1x_gpus()),
            Some(NvidiaPlatform::RtxSpark)
        );
        // gpu.pci_id is not None guards the N1X range check.
        assert_eq!(
            classify_nvidia_platform(
                "win32",
                "arm64",
                "Snapdragon X Elite",
                "nvidia",
                &[gpu("NVIDIA RTX Spark N1X", None)]
            ),
            Some(NvidiaPlatform::Discrete)
        );
        // GPU names are uppercased before the DGX markers match.
        let lowercase_gb10 = vec![gpu("nvidia gb10", None)];
        assert_eq!(
            classify_nvidia_platform("linux", "arm64", "", "nvidia", &lowercase_gb10),
            Some(NvidiaPlatform::DgxSpark)
        );
        // os_family.startswith("linux"): any linux* prefix qualifies.
        assert_eq!(
            classify_nvidia_platform("linux2", "arm64", "", "nvidia", &gb10()),
            Some(NvidiaPlatform::DgxSpark)
        );
        // win32 is matched exactly ("win32 " is not win32), so the CPU
        // marker never fires and an unknown gpu_class yields None.
        assert_eq!(
            classify_nvidia_platform("win32 ", "arm64", N1X_CPU, "unknown", &[]),
            None
        );
    }

    #[test]
    fn n1x_pci_id_range() {
        // Vendor 0x10DE low, device in [0x2E00, 0x2E3F].
        assert!(is_nvidia_n1x_pci_id(0x2E00_10DE));
        assert!(is_nvidia_n1x_pci_id(0x2E03_10DE));
        assert!(is_nvidia_n1x_pci_id(0x2E06_10DE));
        assert!(is_nvidia_n1x_pci_id(0x2E3F_10DE));
        assert!(!is_nvidia_n1x_pci_id(0x2E40_10DE));
        assert!(!is_nvidia_n1x_pci_id(0x2DFF_10DE));
        assert!(!is_nvidia_n1x_pci_id(0x2684_10DE));
        assert!(!is_nvidia_n1x_pci_id(0x2E03_8086));
        assert!(!is_nvidia_n1x_pci_id(0x2E03_10DF));
    }

    #[test]
    fn nvidia_platform_forwards_the_injected_facts() {
        let gpus = n1x_gpus();
        let input = NvidiaPlatformInput {
            os_family: "win32",
            native_arch: "arm64",
            cpu_model: N1X_CPU,
            gpu_class: "nvidia",
            nvidia_gpus: &gpus,
        };
        assert_eq!(nvidia_platform(&input), Some(NvidiaPlatform::RtxSpark));
        let none_input = NvidiaPlatformInput {
            os_family: "linux",
            native_arch: "amd64",
            cpu_model: "Intel Xeon",
            gpu_class: "none",
            nvidia_gpus: &[],
        };
        assert_eq!(nvidia_platform(&none_input), None);
    }

    #[test]
    fn nvidia_platform_serializes_as_upstream_literal_strings() {
        assert_eq!(
            serde_json::to_string(&NvidiaPlatform::RtxSpark).unwrap(),
            "\"rtx_spark\""
        );
        assert_eq!(
            serde_json::to_string(&NvidiaPlatform::DgxSpark).unwrap(),
            "\"dgx_spark\""
        );
        assert_eq!(
            serde_json::to_string(&NvidiaPlatform::Discrete).unwrap(),
            "\"discrete\""
        );
    }
}
