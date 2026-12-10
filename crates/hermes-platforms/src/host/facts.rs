//! Cached OS, architecture, CPU, memory and GPU facts for the current machine.
//!
//! PARITY: `hermes_platform/host/facts.py` @ a6d60ed (whole module).
//!
//! Native architecture remains accurate when the process is emulated: facts read
//! the registry, sysctl, procfs or sysfs — never a subprocess or a GPU driver
//! library. Python's `sys.platform` branching becomes Rust `cfg` branching, and
//! the probes Python loads through `ctypes` are declared directly against the
//! system libraries (`advapi32`/`kernel32`/`user32`/`iphlpapi` on Windows, the C
//! library's `sysctlbyname` on macOS, `getifaddrs`/`getuid` on Unix) — no new
//! crate dependencies.
//!
//! ## Intentional divergences (per the parity contract)
//!
//! - Upstream `gpu_class()` reads `hermes_platform.host.darwin_pci.display_vendor_ids()`
//!   (IOKit) on Intel Macs. `host.darwin_pci` is a separate inventory row owned by
//!   another lane, so the vendor ids arrive as the explicit
//!   `darwin_display_vendor_ids` argument of [`gpu_class`] — this crate's
//!   dependency-safe seam, as in `hermes-agent/src/onboarding_facts.rs`. Because
//!   the input is a parameter, [`gpu_class`] is not memoized; it re-derives its
//!   platform branch on every call (`apple_silicon`, the registry/sysfs reads and
//!   the Linux NVIDIA short-circuit stay fresh).
//! - [`os_family`] and [`process_arch`] are compile-time (`cfg!`) in Rust —
//!   the binary's build target plays the interpreter-build role — so they are not
//!   memoized and [`clear_caches`] has nothing to clear for them; the remaining
//!   facts are cached exactly like upstream's `functools.cache`.
//! - [`os_family`] maps to Python's `sys.platform` spellings (`win32`, `darwin`,
//!   `linux`); other targets answer `unknown` where Python would return a
//!   versioned spelling (`freebsd13`).
//! - The Windows `machine` fallback of [`native_arch`] uses the `cfg!`-derived
//!   process architecture — `PROCESSOR_ARCHITECTURE`'s value on a native binary,
//!   what CPython's `platform.machine()` resolves to on Windows — and the
//!   `IsWow64Process2` probe decides in every healthy case.
//! - No environment reads (task 267's audit): upstream reads `os.environ`
//!   (`PROCESSOR_ARCHITECTURE`) and the interpreter-build constants inside
//!   these functions, but this crate may touch no environment, runtime or
//!   compile-time. The equivalents are derived from the build target with
//!   `cfg!` macros — the same values a binary built for that target would
//!   read — and the environment read itself belongs to the CLI boundary
//!   layer.
//! - [`has_interface_address`] enumerates interfaces with `getifaddrs` (Unix) /
//!   `GetAdaptersAddresses` (Windows) — the same sources as psutil's
//!   `net_if_addrs` — and reports a non-IP host or a failed enumeration as
//!   [`Err`](HasInterfaceAddressError) where upstream raises `ValueError` or
//!   propagates psutil's `OSError`. Raw sockaddr comparison is equivalent to
//!   upstream's per-row `%`-scope strip.
//! - Digit predicates (Python `isdigit`) accept ASCII digits only.
//! - [`NvidiaGpu::pci_id`] is `u64` (Python's int is unbounded); pathological hex
//!   strings that overflow `u64` or are negative map to `None`.
//! - `_read_text` caps files at the upstream byte counts (upstream caps
//!   characters; the probe files are ASCII).

use std::collections::HashMap;
use std::sync::RwLock;

/// Upstream `_ARCH_NAMES`: raw machine spellings to canonical names.
const ARCH_NAMES: &[(&str, &str)] = &[
    ("amd64", "amd64"),
    ("x86_64", "amd64"),
    ("x64", "amd64"),
    ("arm64", "arm64"),
    ("aarch64", "arm64"),
    ("x86", "x86"),
    ("i386", "x86"),
    ("i686", "x86"),
];

/// Upstream `IMAGE_FILE_MACHINE` (public): `IsWow64Process2` machine codes.
pub const IMAGE_FILE_MACHINE: [(u16, &str); 3] =
    [(0x8664, "amd64"), (0xAA64, "arm64"), (0x014C, "x86")];

/// Return a canonical architecture name.
pub fn normalize_arch(raw: Option<&str>) -> &'static str {
    let raw = raw.unwrap_or("").trim().to_lowercase();
    ARCH_NAMES
        .iter()
        .find(|(key, _)| *key == raw)
        .map(|(_, name)| *name)
        .unwrap_or("unknown")
}

/// Upstream error surface of [`has_interface_address`]: upstream raises
/// `ValueError` for a non-IP host and propagates psutil's `OSError` when
/// interfaces cannot be enumerated.
#[derive(Debug, thiserror::Error)]
pub enum HasInterfaceAddressError {
    /// The host is not a numeric IP address (upstream: `ValueError`).
    #[error("invalid IP address: {0}")]
    InvalidAddress(#[from] std::net::AddrParseError),
    /// Interface enumeration failed (upstream: psutil's `OSError`).
    #[error("interface enumeration failed")]
    Enumeration(#[from] std::io::Error),
}

/// Does an interface currently own this numeric IP (not just its network or
/// broadcast)?
///
/// Upstream parses `host` with `ipaddress.ip_address` before enumerating, so a
/// scoped or non-numeric host is an error, not `false`.
pub fn has_interface_address(host: &str) -> Result<bool, HasInterfaceAddressError> {
    let wanted: std::net::IpAddr = host.parse()?;
    Ok(interface_addresses()?.contains(&wanted))
}

/// Return the current platform identifier (`sys.platform`).
pub fn os_family() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

/// This build target's architecture in the env-module constants' spelling,
/// derived from `cfg!` — the compile-time role of those constants, without
/// reading the environment. Unlisted targets spell `unknown`.
fn target_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        "unknown"
    }
}

/// Return the architecture of this process.
///
/// On Windows upstream reads `sysconfig.get_platform()` — the interpreter's own
/// build, which names the process architecture; the Rust binary's build target
/// (derived from `cfg!`, see the module divergences) is exactly that.
pub fn process_arch() -> &'static str {
    normalize_arch(Some(target_arch()))
}

/// Return the native architecture: ``IsWow64Process2``'s native machine, else
/// ``platform.machine()``.
///
/// Upstream's `wow64_native or 0` treats `None` and `Some(0)` the same.
pub fn windows_native_arch(wow64_native: Option<u16>, machine: &str) -> &'static str {
    let code = wow64_native.unwrap_or(0);
    IMAGE_FILE_MACHINE
        .iter()
        .find(|(machine_code, _)| *machine_code == code)
        .map(|(_, name)| *name)
        .unwrap_or_else(|| normalize_arch(Some(machine)))
}

/// Return the machine architecture even when this process is emulated.
pub fn native_arch() -> &'static str {
    NATIVE_ARCH.get_or_init(native_arch_uncached)
}

/// Upstream's `os.environ["PROCESSOR_ARCHITECTURE"]` fallback value for this
/// build target: the process architecture as that variable spells it on a
/// native binary (under emulation, the `IsWow64Process2` result wins before
/// this value is consulted). Other targets spell `""`, like an unset variable.
#[cfg(windows)]
fn windows_machine_spelling() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "AMD64"
    } else if cfg!(target_arch = "aarch64") {
        "ARM64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        ""
    }
}

fn native_arch_uncached() -> &'static str {
    #[cfg(windows)]
    {
        windows_native_arch(
            os_windows::wow64_native_machine(),
            // Upstream reads the env variable here; the `cfg!`-derived value
            // carries the same content (see the module divergences).
            windows_machine_spelling(),
        )
    }
    #[cfg(target_os = "macos")]
    {
        if process_arch() == "amd64" && os_macos::sysctl_int(b"sysctl.proc_translated") == Some(1) {
            return "arm64";
        }
        process_arch()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        process_arch()
    }
}

/// Upstream `_CPU_KEY` (registry path of the first logical processor).
#[cfg(windows)]
const CPU_KEY: &str = "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0";

/// Return the first available CPU or device-tree model.
///
/// `device_tree_model` replaces the empty default upstream callers omit.
pub fn parse_cpuinfo(text: &str, device_tree_model: &str) -> String {
    for key in ["model name", "hardware"] {
        for line in text.lines() {
            if line.to_lowercase().starts_with(key) && line.contains(':') {
                return line.split_once(':').unwrap().1.trim().to_owned();
            }
        }
    }
    device_tree_model
        .replace('\0', "")
        .replace('_', " ")
        .trim()
        .to_owned()
}

/// Read a probe file, capped like upstream `_read_text` and UTF-8 lossy with a
/// stripped BOM (upstream: `utf-8-sig`, `errors="replace"`); unreadable -> `""`.
#[cfg(not(any(windows, target_os = "macos")))]
fn read_text(path: &str, limit: usize) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(limit)]);
    text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned()
}

/// Return the CPU model, or an empty string when unavailable.
pub fn cpu_model() -> String {
    CPU_MODEL.get_or_init(cpu_model_uncached).clone()
}

fn cpu_model_uncached() -> String {
    #[cfg(windows)]
    {
        os_windows::registry_str(CPU_KEY, "ProcessorNameString")
    }
    #[cfg(target_os = "macos")]
    {
        os_macos::sysctl_str(b"machdep.cpu.brand_string")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        parse_cpuinfo(
            &read_text("/proc/cpuinfo", 65_536),
            &read_text("/proc/device-tree/model", 512),
        )
    }
}

/// ARM's MIDR implementer codes, as arm64 Linux prints them in ``CPU implementer``.
const ARM_IMPLEMENTERS: &[(u32, &str)] = &[
    (0x41, "ARM"),
    (0x42, "Broadcom"),
    (0x43, "Cavium"),
    (0x46, "Fujitsu"),
    (0x48, "HiSilicon"),
    (0x4E, "NVIDIA"),
    (0x50, "Ampere"),
    (0x51, "Qualcomm"),
    (0x61, "Apple"),
    (0x69, "Intel"),
    (0x6D, "Microsoft"),
    (0xC0, "Ampere"),
];

/// Return ``vendor_id`` (x86) or the named ``CPU implementer`` (arm64) from
/// ``/proc/cpuinfo``.
pub fn parse_cpuinfo_vendor(text: &str) -> &str {
    // Later lines win, like upstream's dict comprehension.
    let mut fields: HashMap<&str, &str> = HashMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once(':') {
            fields.insert(key.trim(), value.trim());
        }
    }
    if let Some(vendor) = fields.get("vendor_id").filter(|vendor| !vendor.is_empty()) {
        return vendor;
    }
    // `int(fields.get("CPU implementer", ""), 16)`: a missing key, an empty value
    // and a non-hex value all raise `ValueError` upstream -> "".
    let Some(raw) = fields.get("CPU implementer") else {
        return "";
    };
    let hex = raw
        .strip_prefix("0x")
        .or_else(|| raw.strip_prefix("0X"))
        .unwrap_or(raw);
    let Ok(code) = u32::from_str_radix(hex, 16) else {
        return "";
    };
    ARM_IMPLEMENTERS
        .iter()
        .find(|(implementer, _)| *implementer == code)
        .map(|(_, name)| *name)
        .unwrap_or("")
}

/// Return the CPU vendor, or an empty string when unavailable.
///
/// Windows reports the SoC vendor (``NVIDIA`` on an N1X); arm64 Linux reports the
/// core designer.
pub fn cpu_vendor() -> String {
    CPU_VENDOR.get_or_init(cpu_vendor_uncached).clone()
}

fn cpu_vendor_uncached() -> String {
    #[cfg(windows)]
    {
        os_windows::registry_str(CPU_KEY, "VendorIdentifier")
    }
    #[cfg(target_os = "macos")]
    {
        if native_arch() == "arm64" {
            return "Apple".to_owned();
        }
        os_macos::sysctl_str(b"machdep.cpu.vendor")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        parse_cpuinfo_vendor(&read_text("/proc/cpuinfo", 65_536)).to_owned()
    }
}

/// Return ``MemTotal`` from ``/proc/meminfo`` text, in bytes.
pub fn parse_meminfo_total(text: &str) -> Option<u64> {
    for line in text.lines() {
        if line.starts_with("MemTotal:") {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if let Some(kib) = fields.get(1) {
                if py_isdigit(kib) {
                    return kib.parse::<u64>().ok().map(|kib| kib * 1024);
                }
            }
        }
    }
    None
}

/// Python `str.isdigit` on realistic (ASCII) probe input.
fn py_isdigit(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

/// Return the physical memory visible to this OS, or ``None`` when unavailable.
pub fn ram_total_bytes() -> Option<u64> {
    RAM_TOTAL_BYTES.get_or_init(ram_total_bytes_uncached)
}

fn ram_total_bytes_uncached() -> Option<u64> {
    #[cfg(windows)]
    {
        os_windows::ram_total()
    }
    #[cfg(target_os = "macos")]
    {
        // `... or None`: a zero answer is unavailable.
        os_macos::sysctl_u64(b"hw.memsize").filter(|bytes| *bytes != 0)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        parse_meminfo_total(&read_text("/proc/meminfo", 4096))
    }
}

/// PCI vendor ids; a discrete vendor wins over an integrated one on hybrid machines.
const GPU_PCI_VENDORS: &[(&str, &str)] = &[("10de", "nvidia"), ("1002", "amd"), ("8086", "intel")];
const GPU_PRIORITY: [&str; 3] = ["nvidia", "amd", "intel"];
#[cfg(windows)]
const DISPLAY_CLASS_KEY: &str =
    "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}";
#[cfg(any(windows, target_os = "linux"))]
const GPU_SCAN_LIMIT: usize = 16;

fn gpu_pci_vendor(id: &str) -> Option<&'static str> {
    let id = id.trim().to_lowercase();
    let id = id.strip_prefix("0x").unwrap_or(&id);
    GPU_PCI_VENDORS
        .iter()
        .find(|(vendor, _)| *vendor == id)
        .map(|(_, name)| *name)
}

/// Return the highest-priority GPU class for PCI vendor ids, or ``none``.
///
/// ``unknown`` when devices were seen but none of their vendor ids could be read.
pub fn classify_gpu_vendors(vendor_ids: &[String]) -> &'static str {
    if !vendor_ids.is_empty() && vendor_ids.iter().all(|id| id.trim().is_empty()) {
        return "unknown";
    }
    let found: Vec<Option<&'static str>> = vendor_ids.iter().map(|id| gpu_pci_vendor(id)).collect();
    GPU_PRIORITY
        .iter()
        .copied()
        .find(|name| found.contains(&Some(*name)))
        .unwrap_or("none")
}

/// PCI vendor ids of DRM cards; ``None`` when sysfs exposes no DRM tree at all.
#[cfg(not(any(windows, target_os = "macos")))]
fn linux_gpu_vendor_ids() -> Option<Vec<String>> {
    let entries = match std::fs::read_dir("/sys/class/drm") {
        Ok(entries) => entries,
        Err(_) => return None,
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names.truncate(GPU_SCAN_LIMIT * 4);
    let cards: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with("card") && !name.contains('-'))
        .take(GPU_SCAN_LIMIT)
        .collect();
    Some(
        cards
            .iter()
            .map(|card| {
                read_text(&format!("/sys/class/drm/{card}/device/vendor"), 16)
                    .trim()
                    .to_owned()
            })
            .collect(),
    )
}

fn hex_after(text: &str, tag: &str) -> String {
    match text.split_once(tag) {
        Some((_, rest)) => rest.chars().take(4).collect(),
        None => String::new(),
    }
}

/// ``(vendor id, device id, description)`` per adapter from
/// ``(subkey, MatchingDeviceId, DriverDesc)`` rows.
///
/// Virtual adapters (no ``VEN_`` id, such as the remote-display driver) are
/// skipped; an adapter subkey without a readable id keeps empty ids so it counts
/// as unreadable.
pub fn parse_windows_display_adapters(
    rows: &[(&str, &str, &str)],
) -> Vec<(String, String, String)> {
    let mut adapters = Vec::new();
    for (subkey, matching_id, description) in rows {
        let upper = matching_id.to_uppercase();
        if upper.contains("VEN_") {
            adapters.push((
                hex_after(&upper, "VEN_"),
                hex_after(&upper, "DEV_"),
                (*description).to_owned(),
            ));
        } else if py_isdigit(subkey) && matching_id.is_empty() {
            adapters.push((String::new(), String::new(), (*description).to_owned()));
        }
    }
    adapters
}

/// Display-class registry rows (upstream `_windows_display_adapters`, cached):
/// ``None`` when the class key cannot be opened.
#[cfg(windows)]
fn windows_display_adapters() -> Option<Vec<(String, String, String)>> {
    WINDOWS_DISPLAY_ADAPTERS
        .get_or_init(os_windows::display_adapter_rows)
        .clone()
}

/// The WSL GPU bridge mounts the Windows NVIDIA driver's CUDA library here only
/// when that driver is installed.
#[cfg(not(any(windows, target_os = "macos")))]
const WSL_NVIDIA_CUDA: &str = "/usr/lib/wsl/lib/libcuda.so.1";

/// Return ``nvidia``/``amd``/``intel``/``apple_silicon``/``none``, or ``unknown``.
///
/// Apple silicon by architecture; Intel Macs by the IOKit PCI display
/// controllers of `host.darwin_pci` (passed in — see the module divergences);
/// Windows by the display-class registry; Linux by the NVIDIA driver's procfs,
/// the WSL GPU bridge, then sysfs DRM cards.
pub fn gpu_class(darwin_display_vendor_ids: Option<&[String]>) -> &'static str {
    #[cfg(not(target_os = "macos"))]
    let _ = darwin_display_vendor_ids;
    #[cfg(target_os = "macos")]
    {
        if native_arch() == "arm64" {
            return "apple_silicon";
        }
        match darwin_display_vendor_ids {
            None => "unknown",
            Some(vendor_ids) => classify_gpu_vendors(vendor_ids),
        }
    }
    #[cfg(windows)]
    {
        let vendors = windows_display_adapters().map(|adapters| {
            adapters
                .into_iter()
                .map(|(vendor, _, _)| vendor)
                .collect::<Vec<_>>()
        });
        match vendors {
            None => "unknown",
            Some(vendor_ids) => classify_gpu_vendors(&vendor_ids),
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        if std::path::Path::new("/proc/driver/nvidia/version").exists()
            || std::path::Path::new(WSL_NVIDIA_CUDA).exists()
        {
            return "nvidia";
        }
        match linux_gpu_vendor_ids() {
            None => "unknown",
            Some(vendor_ids) => classify_gpu_vendors(&vendor_ids),
        }
    }
}

#[cfg(target_os = "linux")]
const NVIDIA_PROC_GPUS: &str = "/proc/driver/nvidia/gpus";
const NVIDIA_PCI_VENDOR: u64 = 0x10DE;
#[cfg(target_os = "linux")]
const SYS_PCI_DEVICES: &str = "/sys/bus/pci/devices";

/// Return the ``Model:`` value of a ``/proc/driver/nvidia/gpus/<bus>/information``
/// file.
pub fn parse_nvidia_gpu_model(information: &str) -> &str {
    for line in information.lines() {
        if line.starts_with("Model:") {
            return line.split_once(':').unwrap().1.trim();
        }
    }
    ""
}

/// Name and PCI id of one NVIDIA GPU (`NvidiaGpu` upstream NamedTuple).
///
/// `pci_id` uses NVML packing: device id above the 16-bit vendor id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvidiaGpu {
    pub name: String,
    pub pci_id: Option<u64>,
}

/// Upstream `_pci_id`: NVML packing with Python's prefix-tolerant `int(x, 16)`.
fn pci_id(device_hex: &str) -> Option<u64> {
    let hex = device_hex
        .strip_prefix("0x")
        .or_else(|| device_hex.strip_prefix("0X"))
        .unwrap_or(device_hex);
    u64::from_str_radix(hex, 16).ok().and_then(|device| {
        device
            .checked_shl(16)
            .map(|device| device | NVIDIA_PCI_VENDOR)
    })
}

/// The NVIDIA entries of parsed Windows display adapters.
pub fn nvidia_gpus_from_adapters(adapters: &[(String, String, String)]) -> Vec<NvidiaGpu> {
    adapters
        .iter()
        .filter(|(vendor, _, _)| vendor.to_lowercase() == "10de")
        .map(|(_, device, description)| NvidiaGpu {
            name: description.clone(),
            pci_id: pci_id(device),
        })
        .collect()
}

/// Name and PCI id of each NVIDIA GPU: Linux driver procfs with sysfs PCI ids
/// (the Windows registry path is `cfg`-gated); empty elsewhere or without the
/// driver.
#[cfg(target_os = "linux")]
fn linux_nvidia_gpus() -> Vec<NvidiaGpu> {
    let Ok(entries) = std::fs::read_dir(NVIDIA_PROC_GPUS) else {
        return Vec::new();
    };
    let mut buses: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    buses.sort();
    buses.truncate(GPU_SCAN_LIMIT);
    let mut gpus = Vec::new();
    for bus in buses {
        let information = format!("{NVIDIA_PROC_GPUS}/{bus}/information");
        let name = parse_nvidia_gpu_model(&read_text(&information, 4096)).to_owned();
        if name.is_empty() {
            continue;
        }
        let device = read_text(&format!("{SYS_PCI_DEVICES}/{bus}/device"), 16);
        let device = device.trim();
        let device = device.strip_prefix("0x").unwrap_or(device);
        gpus.push(NvidiaGpu {
            name,
            pci_id: pci_id(device),
        });
    }
    gpus
}

/// Name and PCI id of each NVIDIA GPU: the Windows display-class registry, or
/// Linux driver procfs with sysfs PCI ids; empty elsewhere or without the driver.
pub fn nvidia_gpus() -> Vec<NvidiaGpu> {
    NVIDIA_GPUS.get_or_init(nvidia_gpus_uncached).clone()
}

fn nvidia_gpus_uncached() -> Vec<NvidiaGpu> {
    #[cfg(windows)]
    {
        match windows_display_adapters() {
            None => Vec::new(),
            Some(adapters) => nvidia_gpus_from_adapters(&adapters),
        }
    }
    #[cfg(target_os = "linux")]
    {
        linux_nvidia_gpus()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Vec::new()
    }
}

/// This process's Windows session id; None off Windows or when it cannot be
/// read. Session 0 holds services and Win32-OpenSSH logins, never a user's
/// desktop.
pub fn windows_session_id() -> Option<u32> {
    #[cfg(windows)]
    {
        os_windows::session_id()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Return whether this process can reach an interactive user session.
pub fn interactive_session() -> bool {
    #[cfg(windows)]
    {
        windows_interactive_session()
    }
    #[cfg(target_os = "linux")]
    {
        linux_interactive_session()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        true
    }
}

#[cfg(windows)]
fn windows_interactive_session() -> bool {
    let Some(session) = windows_session_id() else {
        return false;
    };
    if session == 0 {
        return false;
    }
    let active = os_windows::active_console_session_id();
    if active != 0xFFFF_FFFF && active == session {
        return true;
    }
    os_windows::process_window_station() != 0
}

#[cfg(target_os = "linux")]
fn linux_interactive_session() -> bool {
    let session = read_text("/proc/self/sessionid", 64);
    let session = session.trim();
    if session.is_empty() || session == "4294967295" {
        return false;
    }
    std::path::Path::new(&format!("/run/user/{}", os_unix::getuid())).is_dir()
}

/// Clear every cached host fact.
///
/// Upstream also clears `os_family`/`process_arch`/`gpu_class`; those are
/// compile-time or parameter-fed here (see the module divergences), so there is
/// nothing to clear for them.
pub fn clear_caches() {
    NATIVE_ARCH.clear();
    CPU_MODEL.clear();
    CPU_VENDOR.clear();
    RAM_TOTAL_BYTES.clear();
    NVIDIA_GPUS.clear();
    WINDOWS_DISPLAY_ADAPTERS.clear();
}

/// `functools.cache` for one fact: computed once, cleared by [`clear_caches`].
struct Cache<T>(RwLock<Option<T>>);

impl<T> Cache<T> {
    const fn new() -> Self {
        Cache(RwLock::new(None))
    }
}

impl<T: Clone> Cache<T> {
    fn get_or_init(&self, init: impl FnOnce() -> T) -> T {
        if let Some(value) = self.0.read().unwrap().clone() {
            return value;
        }
        let mut guard = self.0.write().unwrap();
        if let Some(value) = guard.clone() {
            return value;
        }
        let value = init();
        *guard = Some(value.clone());
        value
    }

    fn clear(&self) {
        *self.0.write().unwrap() = None;
    }
}

static NATIVE_ARCH: Cache<&'static str> = Cache::new();
static CPU_MODEL: Cache<String> = Cache::new();
static CPU_VENDOR: Cache<String> = Cache::new();
static RAM_TOTAL_BYTES: Cache<Option<u64>> = Cache::new();
static NVIDIA_GPUS: Cache<Vec<NvidiaGpu>> = Cache::new();
static WINDOWS_DISPLAY_ADAPTERS: Cache<Option<Vec<(String, String, String)>>> = Cache::new();

/// Interface enumeration for [`has_interface_address`] on Unix: `getifaddrs`,
/// the same source psutil's `net_if_addrs` walks. The address is read straight
/// out of the binary sockaddr, so no `%`-scope suffix can appear.
#[cfg(unix)]
fn interface_addresses() -> Result<Vec<std::net::IpAddr>, std::io::Error> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::os::raw::c_char;
    use std::ptr::null_mut;

    #[repr(C)]
    struct Ifaddrs {
        next: *mut Ifaddrs,
        _name: *mut c_char,
        _flags: u32,
        addr: *mut Sockaddr,
        _netmask: *mut Sockaddr,
        _ifu: *mut Sockaddr,
        _data: *mut std::os::raw::c_void,
    }

    #[repr(C)]
    struct Sockaddr {
        data: [u8; 16],
    }

    extern "C" {
        fn getifaddrs(ifap: *mut *mut Ifaddrs) -> i32;
        fn freeifaddrs(ifa: *mut Ifaddrs);
    }

    const AF_INET: u16 = 2;
    #[cfg(target_os = "macos")]
    const AF_INET6: u16 = 30;
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "freebsd"))))]
    const AF_INET6: u16 = 10;
    #[cfg(target_os = "freebsd")]
    const AF_INET6: u16 = 28;

    // BSD sockaddrs carry a length byte before the family byte; Linux does not.
    #[cfg(target_os = "macos")]
    fn sockaddr_family(sa: &Sockaddr) -> u16 {
        sa.data[1] as u16
    }
    #[cfg(not(target_os = "macos"))]
    fn sockaddr_family(sa: &Sockaddr) -> u16 {
        u16::from_ne_bytes([sa.data[0], sa.data[1]])
    }

    let mut head: *mut Ifaddrs = null_mut();
    // SAFETY: getifaddrs fills a malloc'd list that freeifaddrs releases below.
    if unsafe { getifaddrs(&mut head) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut addresses = Vec::new();
    let mut cursor = head;
    while !cursor.is_null() {
        // SAFETY: cursor is part of the getifaddrs list, valid until freeifaddrs.
        let entry = unsafe { &*cursor };
        let sa = entry.addr;
        if !sa.is_null() {
            // SAFETY: the family bytes are always valid in a sockaddr.
            let family = unsafe { sockaddr_family(&*sa) };
            let base = sa as *const u8;
            // sockaddr_in.sin_addr sits at offset 4, sockaddr_in6.sin6_addr at 8.
            let address = match family {
                AF_INET => {
                    let octets = unsafe { std::slice::from_raw_parts(base.add(4), 4) };
                    Some(IpAddr::V4(Ipv4Addr::new(
                        octets[0], octets[1], octets[2], octets[3],
                    )))
                }
                AF_INET6 => {
                    let octets = unsafe { std::slice::from_raw_parts(base.add(8), 16) };
                    let mut bytes = [0u8; 16];
                    bytes.copy_from_slice(octets);
                    Some(IpAddr::V6(Ipv6Addr::from(bytes)))
                }
                _ => None,
            };
            if let Some(address) = address {
                addresses.push(address);
            }
        }
        cursor = entry.next;
    }
    // SAFETY: releases the list obtained by getifaddrs above.
    unsafe { freeifaddrs(head) };
    Ok(addresses)
}

/// Interface enumeration for [`has_interface_address`] on Windows:
/// `GetAdaptersAddresses` over the unicast/anycast/multicast/DNS rows psutil's
/// `net_if_addrs` walks.
#[cfg(windows)]
fn interface_addresses() -> Result<Vec<std::net::IpAddr>, std::io::Error> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::ptr::null_mut;

    #[repr(C)]
    struct Sockaddr {
        family: u16,
        _data: [u8; 14],
    }

    #[repr(C)]
    struct IpAdapterAddressEntry {
        _length: u32,
        next: *mut IpAdapterAddressEntry,
        sockaddress: *mut Sockaddr,
    }

    // Only the prefix up to FirstDnsServerAddress is read; the buffer itself is
    // sized by the API, so the truncated Rust type is never oversized.
    #[repr(C)]
    struct IpAdapterAddresses {
        _header: u64,
        next: *mut IpAdapterAddresses,
        _adapter_name: *mut std::os::raw::c_char,
        first_unicast: *mut IpAdapterAddressEntry,
        first_anycast: *mut IpAdapterAddressEntry,
        first_multicast: *mut IpAdapterAddressEntry,
        first_dns_server: *mut IpAdapterAddressEntry,
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetAdaptersAddresses(
            family: u32,
            flags: u32,
            reserved: *mut std::os::raw::c_void,
            addresses: *mut u8,
            size: *mut u32,
        ) -> u32;
    }

    const AF_UNSPEC: u32 = 0;
    const GAA_FLAG_INCLUDE_ALL_INTERFACES: u32 = 0x0100;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    const ERROR_NO_DATA: u32 = 232;
    const AF_INET: u16 = 2;
    const AF_INET6: u16 = 23;

    let mut size: u32 = 0;
    // SAFETY: size probe with a null buffer, then a correctly sized buffer.
    let status = unsafe {
        GetAdaptersAddresses(
            AF_UNSPEC,
            GAA_FLAG_INCLUDE_ALL_INTERFACES,
            null_mut(),
            null_mut(),
            &mut size,
        )
    };
    if status == 0 {
        return Ok(Vec::new());
    }
    if status != ERROR_BUFFER_OVERFLOW {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    let mut buffer = vec![0u8; size as usize];
    let status = unsafe {
        GetAdaptersAddresses(
            AF_UNSPEC,
            GAA_FLAG_INCLUDE_ALL_INTERFACES,
            null_mut(),
            buffer.as_mut_ptr(),
            &mut size,
        )
    };
    if status == ERROR_NO_DATA {
        return Ok(Vec::new());
    }
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    let mut addresses = Vec::new();
    let mut adapter = buffer.as_ptr() as *const IpAdapterAddresses;
    while !adapter.is_null() {
        // SAFETY: adapter points into the API-allocated list.
        let current = unsafe { &*adapter };
        for list in [
            current.first_unicast,
            current.first_anycast,
            current.first_multicast,
            current.first_dns_server,
        ] {
            let mut entry = list;
            while !entry.is_null() {
                // SAFETY: entry is part of the adapter's address list.
                let item = unsafe { &*entry };
                if !item.sockaddress.is_null() {
                    // SAFETY: the family field is always valid in a sockaddr.
                    let family = unsafe { (*item.sockaddress).family };
                    let base = item.sockaddress as *const u8;
                    // sockaddr_in.sin_addr sits at offset 4, sockaddr_in6.sin6_addr at 8.
                    let address = match family {
                        AF_INET => {
                            let octets = unsafe { std::slice::from_raw_parts(base.add(4), 4) };
                            Some(IpAddr::V4(Ipv4Addr::new(
                                octets[0], octets[1], octets[2], octets[3],
                            )))
                        }
                        AF_INET6 => {
                            let octets = unsafe { std::slice::from_raw_parts(base.add(8), 16) };
                            let mut bytes = [0u8; 16];
                            bytes.copy_from_slice(octets);
                            Some(IpAddr::V6(Ipv6Addr::from(bytes)))
                        }
                        _ => None,
                    };
                    if let Some(address) = address {
                        addresses.push(address);
                    }
                }
                entry = item.next;
            }
        }
        adapter = current.next;
    }
    Ok(addresses)
}

/// Interface enumeration elsewhere: there is no psutil to fall back on.
#[cfg(not(any(unix, windows)))]
fn interface_addresses() -> Result<Vec<std::net::IpAddr>, std::io::Error> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "interface enumeration is unavailable on this platform",
    ))
}

/// Windows probes: the registry and kernel/user calls Python reaches through
/// `winreg` and `ctypes`.
#[cfg(windows)]
mod os_windows {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;

    use super::{parse_windows_display_adapters, DISPLAY_CLASS_KEY, GPU_SCAN_LIMIT};

    type Hkey = isize;

    const HKEY_LOCAL_MACHINE: Hkey = 0x8000_0002;
    const KEY_READ: u32 = 0x20019;
    const ERROR_MORE_DATA: i32 = 234;
    const REG_SZ: u32 = 1;
    const REG_EXPAND_SZ: u32 = 2;
    const REG_DWORD: u32 = 4;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            key: Hkey,
            subkey: *const u16,
            options: u32,
            access: u32,
            result: *mut Hkey,
        ) -> i32;
        fn RegQueryValueExW(
            key: Hkey,
            value_name: *const u16,
            reserved: *mut u32,
            value_type: *mut u32,
            data: *mut u8,
            data_size: *mut u32,
        ) -> i32;
        fn RegEnumKeyW(key: Hkey, index: u32, name: *mut u16, name_size: u32) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn ProcessIdToSessionId(process_id: u32, session_id: *mut u32) -> i32;
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
        fn IsWow64Process2(
            process: isize,
            process_machine: *mut u16,
            native_machine: *mut u16,
        ) -> i32;
        fn GetCurrentProcess() -> isize;
        fn WTSGetActiveConsoleSessionId() -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetProcessWindowStation() -> isize;
    }

    fn wide(value: &str) -> Vec<u16> {
        OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn from_wide(chars: &[u16]) -> String {
        let len = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
        String::from_utf16_lossy(&chars[..len])
    }

    /// Upstream `_winreg_str`: string value under HKLM, stripped; "" on any
    /// registry error. SZ/EXPAND_SZ read as text, DWORD as its decimal form.
    pub(super) fn registry_str(subkey: &str, value_name: &str) -> String {
        let mut key: Hkey = 0;
        // SAFETY: registry FFI; the key is closed on every path below.
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                wide(subkey).as_ptr(),
                0,
                KEY_READ,
                &mut key,
            )
        };
        if opened != 0 {
            return String::new();
        }
        let name = wide(value_name);
        let mut value_type: u32 = 0;
        let mut size: u32 = 0;
        // SAFETY: two-call value query; the buffer is sized by the first call.
        let status = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                null_mut(),
                &mut value_type,
                null_mut(),
                &mut size,
            )
        };
        let mut data = vec![0u8; (size as usize).max(8)];
        let status = if status == 0 || status == ERROR_MORE_DATA {
            unsafe {
                RegQueryValueExW(
                    key,
                    name.as_ptr(),
                    null_mut(),
                    &mut value_type,
                    data.as_mut_ptr(),
                    &mut size,
                )
            }
        } else {
            status
        };
        // SAFETY: the key was opened above.
        unsafe { RegCloseKey(key) };
        if status != 0 {
            return String::new();
        }
        let data = &data[..(size as usize).min(data.len())];
        let value = match value_type {
            REG_SZ | REG_EXPAND_SZ => {
                let chars: Vec<u16> = data
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
                from_wide(&chars)
            }
            REG_DWORD if data.len() >= 4 => {
                u32::from_le_bytes([data[0], data[1], data[2], data[3]]).to_string()
            }
            _ => String::new(),
        };
        value.trim().to_owned()
    }

    /// `IsWow64Process2`'s native machine, or `None` when the call fails or
    /// reports zero (upstream `_wow64_native_machine`).
    pub(super) fn wow64_native_machine() -> Option<u16> {
        let mut process_machine: u16 = 0;
        let mut native_machine: u16 = 0;
        // SAFETY: plain FFI query on the current pseudo-process handle.
        let ok = unsafe {
            IsWow64Process2(
                GetCurrentProcess(),
                &mut process_machine,
                &mut native_machine,
            )
        };
        if ok == 0 {
            return None;
        }
        Some(native_machine).filter(|machine| *machine != 0)
    }

    /// `GlobalMemoryStatusEx`'s `ullTotalPhys`, or `None` on failure/zero
    /// (upstream `_windows_ram_total`).
    pub(super) fn ram_total() -> Option<u64> {
        #[repr(C)]
        struct MemoryStatusEx {
            _length: u32,
            _memory_load: u32,
            total_phys: u64,
            _avail_phys: u64,
            _total_page_file: u64,
            _avail_page_file: u64,
            _total_virtual: u64,
            _avail_virtual: u64,
            _avail_extended_virtual: u64,
        }
        let mut status = MemoryStatusEx {
            _length: std::mem::size_of::<MemoryStatusEx>() as u32,
            _memory_load: 0,
            total_phys: 0,
            _avail_phys: 0,
            _total_page_file: 0,
            _avail_page_file: 0,
            _total_virtual: 0,
            _avail_virtual: 0,
            _avail_extended_virtual: 0,
        };
        // SAFETY: the buffer's dwLength declares its size to the API.
        let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
        if ok == 0 {
            return None;
        }
        Some(status.total_phys).filter(|bytes| *bytes != 0)
    }

    /// `ProcessIdToSessionId` for this process, or `None` on failure.
    pub(super) fn session_id() -> Option<u32> {
        let mut session: u32 = 0;
        // SAFETY: plain FFI query on this process id.
        let ok = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
        if ok == 0 {
            return None;
        }
        Some(session)
    }

    /// `WTSGetActiveConsoleSessionId`.
    pub(super) fn active_console_session_id() -> u32 {
        // SAFETY: parameterless FFI query.
        unsafe { WTSGetActiveConsoleSessionId() }
    }

    /// `GetProcessWindowStation` as a truthy handle (upstream: `bool(...)`).
    pub(super) fn process_window_station() -> isize {
        // SAFETY: parameterless FFI query; the handle is not dereferenced.
        unsafe { GetProcessWindowStation() }
    }

    /// Upstream `_windows_display_adapters`: the display-class registry's first
    /// `GPU_SCAN_LIMIT` subkeys as `(subkey, MatchingDeviceId, DriverDesc)` rows,
    /// parsed; `None` when the class key cannot be opened.
    pub(super) fn display_adapter_rows() -> Option<Vec<(String, String, String)>> {
        let mut root: Hkey = 0;
        // SAFETY: registry FFI; the key is closed on every path below.
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                wide(DISPLAY_CLASS_KEY).as_ptr(),
                0,
                KEY_READ,
                &mut root,
            )
        };
        if opened != 0 {
            return None;
        }
        let mut rows = Vec::new();
        for index in 0..GPU_SCAN_LIMIT as u32 {
            let mut name = [0u16; 257];
            // SAFETY: the name buffer outlives the call.
            let status = unsafe { RegEnumKeyW(root, index, name.as_mut_ptr(), 257) };
            if status != 0 {
                break;
            }
            let subkey = from_wide(&name);
            let path = format!("{DISPLAY_CLASS_KEY}\\{subkey}");
            rows.push((
                subkey,
                registry_str(&path, "MatchingDeviceId"),
                registry_str(&path, "DriverDesc"),
            ));
        }
        // SAFETY: the key was opened above.
        unsafe { RegCloseKey(root) };
        let borrowed: Vec<(&str, &str, &str)> = rows
            .iter()
            .map(|(subkey, matching, description)| {
                (subkey.as_str(), matching.as_str(), description.as_str())
            })
            .collect();
        Some(parse_windows_display_adapters(&borrowed))
    }
}

/// macOS probes: `sysctlbyname`, which Python reaches through `ctypes` and
/// `ctypes.util.find_library("c")`.
#[cfg(target_os = "macos")]
mod os_macos {
    use std::os::raw::{c_char, c_int, c_void};
    use std::ptr::null_mut;

    extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }

    fn c_name(name: &[u8]) -> Vec<c_char> {
        name.iter()
            .map(|&byte| byte as c_char)
            .chain(std::iter::once(0))
            .collect()
    }

    /// Upstream `_sysctl_int`.
    pub(super) fn sysctl_int(name: &[u8]) -> Option<i32> {
        let cname = c_name(name);
        let mut value: c_int = 0;
        let mut size = std::mem::size_of::<c_int>();
        // SAFETY: sysctlbyname writes exactly `size_of::<c_int>()` bytes.
        if unsafe {
            sysctlbyname(
                cname.as_ptr(),
                (&mut value as *mut c_int).cast(),
                &mut size,
                null_mut(),
                0,
            )
        } != 0
        {
            return None;
        }
        Some(value)
    }

    /// Upstream `_sysctl_u64`.
    pub(super) fn sysctl_u64(name: &[u8]) -> Option<u64> {
        let cname = c_name(name);
        let mut value: u64 = 0;
        let mut size = std::mem::size_of::<u64>();
        // SAFETY: sysctlbyname writes exactly `size_of::<u64>()` bytes.
        if unsafe {
            sysctlbyname(
                cname.as_ptr(),
                (&mut value as *mut u64).cast(),
                &mut size,
                null_mut(),
                0,
            )
        } != 0
        {
            return None;
        }
        Some(value)
    }

    /// Upstream `_sysctl_str`: size query, then read and decode the C string.
    pub(super) fn sysctl_str(name: &[u8]) -> String {
        let cname = c_name(name);
        let mut size: usize = 0;
        // SAFETY: null oldp asks for the required size only.
        if unsafe { sysctlbyname(cname.as_ptr(), null_mut(), &mut size, null_mut(), 0) } != 0 {
            return String::new();
        }
        if size == 0 {
            return String::new();
        }
        let mut buffer = vec![0u8; size];
        // SAFETY: the buffer was sized by the size query above.
        let ok = unsafe {
            sysctlbyname(
                cname.as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut size,
                null_mut(),
                0,
            )
        };
        if ok != 0 {
            return String::new();
        }
        let valid = &buffer[..size.min(buffer.len())];
        let len = valid
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(valid.len());
        String::from_utf8_lossy(&valid[..len]).trim().to_owned()
    }
}

/// `getuid`, which Python reaches through `os.getuid` (libc, already linked by
/// std on this target).
#[cfg(target_os = "linux")]
mod os_unix {
    extern "C" {
        #[link_name = "getuid"]
        fn getuid_libc() -> u32;
    }

    pub(super) fn getuid() -> u32 {
        // SAFETY: parameterless libc query.
        unsafe { getuid_libc() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Upstream test_facts.py: the canonical names.
    #[test]
    fn normalize_arch_canonicalizes() {
        assert_eq!(normalize_arch(Some("AMD64")), "amd64");
        assert_eq!(normalize_arch(Some("x86_64")), "amd64");
        assert_eq!(normalize_arch(Some("aarch64")), "arm64");
        assert_eq!(normalize_arch(Some("ARM64")), "arm64");
        assert_eq!(normalize_arch(Some("i386")), "x86");
        assert_eq!(normalize_arch(Some("weird")), "unknown");
        assert_eq!(normalize_arch(None), "unknown");
        assert_eq!(normalize_arch(Some("  x86_64 ")), "amd64");
    }

    // Upstream test_facts.py: IsWow64Process2's native machine wins; without it
    // platform.machine() is normalized.
    #[test]
    fn windows_native_arch_precedence() {
        assert_eq!(windows_native_arch(Some(0xAA64), "AMD64"), "arm64");
        // x64 Python on an N1X, measured: platform.machine() is native.
        assert_eq!(windows_native_arch(Some(0xAA64), "ARM64"), "arm64");
        assert_eq!(windows_native_arch(None, "x86_64"), "amd64");
        assert_eq!(windows_native_arch(None, "unknown"), "unknown");
        assert_eq!(windows_native_arch(Some(0x8664), "AMD64"), "amd64");
        assert_eq!(windows_native_arch(Some(0x014C), "AMD64"), "x86");
        assert_eq!(windows_native_arch(Some(0), "x86_64"), "amd64");
    }

    // Display-class registry rows measured on an NVIDIA N1X laptop (upstream).
    const N1X_DISPLAY_ROWS: &[(&str, &str, &str)] = &[
        (
            "0000",
            r"pci\ven_10de&dev_2e03&subsys_33091043",
            "NVIDIA RTX Spark N1X (6144-core Blackwell RTX GPU)",
        ),
        ("0001", r"acpi\ven_nvda&dev_200a&rev_0034", "NVIDIA NPU"),
        (
            "0002",
            r"pci\ven_10de&dev_2e06&subsys_33091043",
            "NVIDIA RTX Spark N1X (5120-core Blackwell RTX GPU)",
        ),
        (
            "0003",
            "RdpIdd_IndirectDisplay",
            "Microsoft Remote Display Adapter",
        ),
        ("Configuration", "", ""),
    ];

    fn n1x_adapters() -> Vec<(String, String, String)> {
        parse_windows_display_adapters(N1X_DISPLAY_ROWS)
    }

    // Upstream test_facts.py: the N1X rows classify as nvidia, the remote-display
    // driver alone as none, and an unreadable adapter as unknown.
    #[test]
    fn windows_display_adapters_classify_the_gpu() {
        let adapters = n1x_adapters();
        let vendors: Vec<String> = adapters
            .iter()
            .map(|(vendor, _, _)| vendor.clone())
            .collect();
        assert_eq!(classify_gpu_vendors(&vendors), "nvidia");

        let remote = parse_windows_display_adapters(&[(
            "0000",
            "RdpIdd_IndirectDisplay",
            "Microsoft Remote Display Adapter",
        )]);
        let vendors: Vec<String> = remote.iter().map(|(vendor, _, _)| vendor.clone()).collect();
        assert_eq!(classify_gpu_vendors(&vendors), "none");

        let unreadable = parse_windows_display_adapters(&[("0000", "", "")]);
        let vendors: Vec<String> = unreadable
            .iter()
            .map(|(vendor, _, _)| vendor.clone())
            .collect();
        assert_eq!(classify_gpu_vendors(&vendors), "unknown");
    }

    #[test]
    fn parse_windows_display_adapters_shapes_rows() {
        assert_eq!(
            n1x_adapters(),
            vec![
                (
                    "10DE".to_owned(),
                    "2E03".to_owned(),
                    "NVIDIA RTX Spark N1X (6144-core Blackwell RTX GPU)".to_owned()
                ),
                (
                    "NVDA".to_owned(),
                    "200A".to_owned(),
                    "NVIDIA NPU".to_owned()
                ),
                (
                    "10DE".to_owned(),
                    "2E06".to_owned(),
                    "NVIDIA RTX Spark N1X (5120-core Blackwell RTX GPU)".to_owned()
                ),
            ]
        );
    }

    // Upstream test_facts.py: vendor_id wins, CPU implementer maps through the
    // ARM table, unknown codes and missing keys answer "".
    #[test]
    fn parse_cpuinfo_vendor_matches_upstream() {
        assert_eq!(
            parse_cpuinfo_vendor(
                "processor : 0\nvendor_id : GenuineIntel\nmodel name : Intel Xeon\n"
            ),
            "GenuineIntel"
        );
        assert_eq!(
            parse_cpuinfo_vendor("processor : 0\nCPU implementer : 0x41\nCPU part : 0xd87\n"),
            "ARM"
        );
        assert_eq!(
            parse_cpuinfo_vendor("processor : 0\nCPU implementer : 0x61\n"),
            "Apple"
        );
        assert_eq!(
            parse_cpuinfo_vendor("processor : 0\nCPU implementer : 0xee\n"),
            ""
        );
        assert_eq!(parse_cpuinfo_vendor("processor : 0\n"), "");
    }

    // Later duplicates win, like upstream's dict comprehension.
    #[test]
    fn parse_cpuinfo_vendor_last_value_wins() {
        assert_eq!(
            parse_cpuinfo_vendor("vendor_id : First\nvendor_id : Second\n"),
            "Second"
        );
    }

    // Upstream test_facts.py: model name beats Hardware, Hardware beats the
    // device-tree model, and the device-tree fallback strips NULs and
    // underscores.
    #[test]
    fn parse_cpuinfo_fallbacks() {
        assert_eq!(
            parse_cpuinfo(
                "Hardware : Fallback board\nmodel name : Primary CPU\n",
                "Ignored_Model\0"
            ),
            "Primary CPU"
        );
        assert_eq!(
            parse_cpuinfo("processor : 0\nHardware : ARM Board\n", "Ignored_Model\0"),
            "ARM Board"
        );
        assert_eq!(
            parse_cpuinfo("processor : 0\n", "Vendor_Board_Name\0"),
            "Vendor Board Name"
        );
        assert_eq!(parse_cpuinfo("", ""), "");
    }

    #[test]
    fn parse_meminfo_total_reads_memtotal() {
        assert_eq!(
            parse_meminfo_total(
                "MemTotal:       16384432 kB\nMemFree:         8192216 kB\n\
                 MemAvailable:   12345678 kB\n"
            ),
            Some(16384432 * 1024)
        );
        assert_eq!(parse_meminfo_total("MemFree:         8192216 kB\n"), None);
        assert_eq!(parse_meminfo_total("MemTotal:       many kB\n"), None);
        assert_eq!(parse_meminfo_total(""), None);
    }

    #[test]
    fn parse_nvidia_gpu_model_reads_model_line() {
        assert_eq!(
            parse_nvidia_gpu_model(
                "Model:           NVIDIA GeForce RTX 3090\nDriver Version: 550.54.14\n"
            ),
            "NVIDIA GeForce RTX 3090"
        );
        assert_eq!(parse_nvidia_gpu_model("Driver Version: 550.54.14\n"), "");
        assert_eq!(parse_nvidia_gpu_model(""), "");
    }

    #[test]
    fn nvidia_gpus_from_adapters_filters_10de() {
        let adapters = n1x_adapters();
        assert_eq!(
            nvidia_gpus_from_adapters(&adapters),
            vec![
                NvidiaGpu {
                    name: "NVIDIA RTX Spark N1X (6144-core Blackwell RTX GPU)".to_owned(),
                    pci_id: Some(0x2E03_10DE),
                },
                NvidiaGpu {
                    name: "NVIDIA RTX Spark N1X (5120-core Blackwell RTX GPU)".to_owned(),
                    pci_id: Some(0x2E06_10DE),
                },
            ]
        );
        let mixed = vec![
            (
                "10DE".to_owned(),
                "2E03".to_owned(),
                "NVIDIA RTX".to_owned(),
            ),
            ("8086".to_owned(), "9A49".to_owned(), "Intel UHD".to_owned()),
            (
                "10de".to_owned(),
                "".to_owned(),
                "Unreadable NVIDIA".to_owned(),
            ),
        ];
        assert_eq!(
            nvidia_gpus_from_adapters(&mixed),
            vec![
                NvidiaGpu {
                    name: "NVIDIA RTX".to_owned(),
                    pci_id: Some(0x2E03_10DE)
                },
                NvidiaGpu {
                    name: "Unreadable NVIDIA".to_owned(),
                    pci_id: None
                },
            ]
        );
    }

    // PCI ids pack the device id above NVIDIA's 16-bit vendor id (NVML packing).
    #[test]
    fn pci_id_packs_device_over_vendor() {
        assert_eq!(pci_id("2E03"), Some(0x2E03 << 16 | 0x10DE));
        assert_eq!(pci_id("0x2E03"), Some(0x2E03 << 16 | 0x10DE));
        assert_eq!(pci_id("0X2E03"), Some(0x2E03 << 16 | 0x10DE));
        assert_eq!(pci_id(""), None);
        assert_eq!(pci_id("nvidia"), None);
    }

    // Priority: nvidia over amd over intel; blank ids mean unreadable, not none.
    #[test]
    fn classify_gpu_vendors_priority() {
        assert_eq!(classify_gpu_vendors(&["0x10DE".to_owned()]), "nvidia");
        assert_eq!(
            classify_gpu_vendors(&["0x8086".to_owned(), "0x10DE".to_owned()]),
            "nvidia"
        );
        assert_eq!(
            classify_gpu_vendors(&["0x8086".to_owned(), "0x1002".to_owned()]),
            "amd"
        );
        assert_eq!(classify_gpu_vendors(&["8086".to_owned()]), "intel");
        assert_eq!(classify_gpu_vendors(&["ffff".to_owned()]), "none");
        assert_eq!(classify_gpu_vendors(&[]), "none");
        assert_eq!(
            classify_gpu_vendors(&["".to_owned(), "  ".to_owned()]),
            "unknown"
        );
    }

    #[test]
    fn has_interface_address_rejects_non_ips() {
        assert!(has_interface_address("not-an-ip").is_err());
        assert!(has_interface_address("").is_err());
    }

    // The loopback address is always owned by an interface (upstream answers
    // true for any locally-assigned numeric IP).
    #[cfg(unix)]
    #[test]
    fn loopback_address_is_owned() {
        assert!(has_interface_address("127.0.0.1").unwrap());
        assert!(!has_interface_address("192.0.2.1").unwrap());
    }

    // Caching: repeated calls agree and clear_caches recomputes (upstream's
    // cleared_fact_caches fixture).
    #[test]
    fn clear_caches_recomputes() {
        clear_caches();
        let first = ram_total_bytes();
        let second = ram_total_bytes();
        clear_caches();
        let third = ram_total_bytes();
        assert_eq!(first, second);
        assert_eq!(second, third);
        clear_caches();
    }

    #[test]
    fn os_family_and_process_arch_are_canonical() {
        // sys.platform spellings on the three main platforms.
        if cfg!(windows) {
            assert_eq!(os_family(), "win32");
        } else if cfg!(target_os = "macos") {
            assert_eq!(os_family(), "darwin");
        } else if cfg!(target_os = "linux") {
            assert_eq!(os_family(), "linux");
        }
        assert!(matches!(
            process_arch(),
            "amd64" | "arm64" | "x86" | "unknown"
        ));
    }

    // Upstream test_facts.py's windows cases monkeypatch the env variable;
    // the `cfg!`-derived spelling normalizes to the same canonical name as
    // the process architecture.
    #[cfg(windows)]
    #[test]
    fn windows_machine_spelling_normalizes_to_process_arch() {
        assert!(matches!(
            windows_machine_spelling(),
            "AMD64" | "ARM64" | "x86" | ""
        ));
        assert_eq!(
            windows_native_arch(None, windows_machine_spelling()),
            process_arch()
        );
    }

    // Upstream test_facts.py @pytest.mark.platforms("linux"): live facts match
    // /proc/cpuinfo.
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_live_cpu_facts_match_cpuinfo() {
        clear_caches();
        let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap();
        assert_eq!(cpu_vendor(), parse_cpuinfo_vendor(&cpuinfo));
        assert!(cpuinfo.contains(&cpu_model()));
        clear_caches();
    }

    // Upstream test_facts.py @pytest.mark.platforms("macos"): live CPU facts.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_live_cpu_facts() {
        clear_caches();
        assert!(!cpu_model().is_empty());
        assert!(!cpu_vendor().is_empty());
        assert!(native_arch() == "arm64" || native_arch() == "amd64");
        clear_caches();
    }

    // Upstream test_facts.py @pytest.mark.platforms("macos"): gpu_class() !=
    // "unknown". Apple silicon needs no IOKit input; Intel Macs need the
    // host.darwin_pci row's vendor ids (module divergence).
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn macos_apple_silicon_gpu_class() {
        clear_caches();
        assert_eq!(gpu_class(None), "apple_silicon");
        clear_caches();
    }

    // Upstream test_facts.py @pytest.mark.platforms("windows"): native_arch()
    // matches the registry's CentralProcessor Identifier.
    #[cfg(windows)]
    #[test]
    fn windows_native_arch_matches_registry_identifier() {
        clear_caches();
        let identifier = os_windows::registry_str(CPU_KEY, "Identifier");
        let expected = if identifier.to_uppercase().starts_with("ARMV8") {
            "arm64"
        } else {
            "amd64"
        };
        assert_eq!(native_arch(), expected);
        clear_caches();
    }
}
