//! Windows graphics adapters as DXGI reports them.
//!
//! Task Manager's "GPU memory" for an adapter is DXGI's dedicated video memory plus
//! shared system memory, and that sum is what Windows lets the adapter allocate. An
//! integrated GPU has almost no dedicated memory, so its shared allowance is its real
//! pool: an Intel Arc B390 on a 31.5 GB machine gets 18 GB. Read through the
//! `dxgi.dll` export table and COM vtables without environment-variable input or
//! subprocesses.
//!
//! ## Documented divergences from `hermes_platform/host/gpu_adapters.py`
//!
//! - Off-Windows behavior is resolved at compile time (`#[cfg]`) instead of
//!   catching the `AttributeError` from `ctypes.WinDLL`; the observable result is
//!   identical: an empty list off Windows.
//! - Upstream loads `dxgi.dll` with `ctypes.WinDLL` (runtime load, no link-time
//!   dependency). The port uses `LoadLibraryExW` with
//!   `LOAD_LIBRARY_SEARCH_DEFAULT_DIRS`, which is the same runtime-load contract
//!   (no PATH / environment-variable input, no link-time `dxgi` import library);
//!   a missing DLL or export fails open to an empty list exactly like
//!   upstream's suppressed `OSError`/`AttributeError`.
//! - Upstream caches with `functools.cache` and returns a fresh-bound tuple per
//!   call; the port keeps one process-wide snapshot in a [`std::sync::OnceLock`]
//!   and returns `&'static [Adapter]` (same values, same order, no per-call copy).
//! - Python's unbounded ints become `u32`/`u64`. DXGI's memory sizes cannot
//!   overflow them, so `Adapter::memory_bytes` addition is exact for every real
//!   adapter, and upstream's `dedicated_bytes >= 0` assertion is structural in
//!   the unsigned type.
//! - `Description` decodes with `String::from_utf16_lossy`; upstream's ctypes
//!   decode is strict (an invalid surrogate pair would raise `UnicodeDecodeError`,
//!   which its `suppress` does not catch). Real adapter descriptions are valid
//!   UTF-16.
//! - The COM layout mirrors (`dxgi::{Guid, Luid, AdapterDesc1}`) are `pub` where
//!   upstream's ctypes structs are private: RULES.md forbids lint suppressions and
//!   the never-read FFI layout fields would trip the dead-code lint. They carry no
//!   behavior beyond what DXGI writes into them.

/// One adapter as DXGI reports it (upstream `Adapter`, a frozen dataclass).
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Adapter {
    /// Adapter name as DXGI reports it, NUL-truncated at 128 UTF-16 units.
    pub description: String,
    /// PCI vendor ID (`DXGI_ADAPTER_DESC1::VendorId`).
    pub vendor_id: u32,
    /// `DXGI_ADAPTER_DESC1::DedicatedVideoMemory`.
    pub dedicated_bytes: u64,
    /// `DXGI_ADAPTER_DESC1::SharedSystemMemory`.
    pub shared_bytes: u64,
    /// `DXGI_ADAPTER_FLAG_SOFTWARE` (Microsoft Basic Render Driver).
    pub software: bool,
}

impl Adapter {
    /// What Windows lets this adapter allocate (Task Manager's GPU memory).
    pub fn memory_bytes(&self) -> u64 {
        self.dedicated_bytes + self.shared_bytes
    }
}

/// Every adapter DXGI enumerates, in its order; empty off Windows or when DXGI can't answer.
pub fn windows_gpu_adapters() -> &'static [Adapter] {
    #[cfg(windows)]
    let adapters: &'static [Adapter] = dxgi::cached();
    #[cfg(not(windows))]
    let adapters: &'static [Adapter] = &[];
    adapters
}

/// The `ctypes` layer: layout mirrors, the COM vtable walk, and the process-wide
/// cache. Compiled out off Windows — the compile-time half of upstream's "empty
/// off Windows" behavior.
#[cfg(windows)]
pub mod dxgi {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use super::Adapter;

    /// `DXGI_ADAPTER_FLAG_SOFTWARE` (Microsoft Basic Render Driver).
    const SOFTWARE_FLAG: u32 = 0x2;
    /// Upstream caps the enumeration at 16 adapters.
    const MAX_ADAPTERS: u32 = 16;
    /// vtable slots: IUnknown::Release, IDXGIFactory1::EnumAdapters1, IDXGIAdapter1::GetDesc1.
    const RELEASE: usize = 2;
    const ENUM_ADAPTERS1: usize = 12;
    const GET_DESC1: usize = 10;
    /// ctypes' default `winmode`: system32/app-dir search only, no PATH, no
    /// environment-variable input.
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x1000;

    /// Upstream `_Guid` — layout parity with the Windows GUID.
    #[repr(C)]
    pub struct Guid {
        pub data1: u32,
        pub data2: u16,
        pub data3: u16,
        pub data4: [u8; 8],
    }

    /// Upstream `_Luid` — layout parity with the Windows LUID.
    #[repr(C)]
    pub struct Luid {
        pub low_part: u32,
        pub high_part: i32,
    }

    /// Upstream `_AdapterDesc1` — layout parity with `DXGI_ADAPTER_DESC1`.
    #[repr(C)]
    pub struct AdapterDesc1 {
        pub description: [u16; 128],
        pub vendor_id: u32,
        pub device_id: u32,
        pub sub_sys_id: u32,
        pub revision: u32,
        pub dedicated_video_memory: usize,
        pub dedicated_system_memory: usize,
        pub shared_system_memory: usize,
        pub adapter_luid: Luid,
        pub flags: u32,
    }

    /// `IID_IDXGIFactory1`, from upstream `_IID_DXGI_FACTORY1`.
    const IID_DXGI_FACTORY1: Guid = Guid {
        data1: 0x770A_AE78,
        data2: 0xF26F,
        data3: 0x4DBA,
        data4: [0xA8, 0x29, 0x25, 0x3C, 0x83, 0xD1, 0xB3, 0x87],
    };

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(filename: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, procname: *const u8) -> *mut c_void;
    }

    type CreateDxgiFactory1Fn = unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> i32;
    type EnumAdapters1Fn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type GetDesc1Fn = unsafe extern "system" fn(*mut c_void, *mut AdapterDesc1) -> i32;
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> i32;

    /// Upstream's `functools.cache`: one DXGI snapshot for the process lifetime.
    static ADAPTERS: OnceLock<Vec<Adapter>> = OnceLock::new();

    /// Upstream `_method(obj, slot, *argtypes)`: read COM vtable slot `slot` and
    /// cast it to the requested function-pointer type.
    unsafe fn vtable_slot<T: Copy>(obj: *mut c_void, slot: usize) -> T {
        let vtable = *(obj as *const *mut c_void);
        std::ptr::read(vtable.add(slot) as *const T)
    }

    /// ctypes converts a `c_wchar * 128` to `str` by stopping at the first NUL.
    pub(super) fn description_string(chars: &[u16; 128]) -> String {
        let len = chars
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(chars.len());
        String::from_utf16_lossy(&chars[..len])
    }

    /// The upstream body: create the factory, walk up to `_MAX_ADAPTERS` adapters,
    /// release every object, and return the adapters DXGI enumerated in order.
    fn enumerate() -> Vec<Adapter> {
        unsafe {
            // ctypes.WinDLL("dxgi"): a missing dxgi.dll or a missing
            // CreateDXGIFactory1 export fails open to an empty list, without
            // environment-variable input or subprocesses.
            let dll: Vec<u16> = "dxgi\0".encode_utf16().collect();
            let module = LoadLibraryExW(
                dll.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            );
            if module.is_null() {
                return Vec::new();
            }
            let proc_address = GetProcAddress(module, b"CreateDXGIFactory1\0".as_ptr());
            if proc_address.is_null() {
                return Vec::new();
            }
            let create: CreateDxgiFactory1Fn = std::mem::transmute(proc_address);

            let mut factory: *mut c_void = std::ptr::null_mut();
            if create(&IID_DXGI_FACTORY1, &mut factory) != 0 {
                return Vec::new(); // upstream returns () before anything is created
            }

            let mut found: Vec<Adapter> = Vec::new();
            let enum_adapters1: EnumAdapters1Fn = vtable_slot(factory, ENUM_ADAPTERS1);
            for index in 0..MAX_ADAPTERS {
                let mut adapter: *mut c_void = std::ptr::null_mut();
                if enum_adapters1(factory, index, &mut adapter) != 0 {
                    break; // DXGI_ERROR_NOT_FOUND ends the list
                }
                let get_desc1: GetDesc1Fn = vtable_slot(adapter, GET_DESC1);
                let mut desc: AdapterDesc1 = std::mem::zeroed();
                if get_desc1(adapter, &mut desc) == 0 {
                    found.push(Adapter {
                        description: description_string(&desc.description),
                        vendor_id: desc.vendor_id,
                        dedicated_bytes: desc.dedicated_video_memory as u64,
                        shared_bytes: desc.shared_system_memory as u64,
                        software: (desc.flags & SOFTWARE_FLAG) != 0,
                    });
                }
                let release: ReleaseFn = vtable_slot(adapter, RELEASE);
                release(adapter); // finally: released even when GetDesc1 failed
            }

            let release_factory: ReleaseFn = vtable_slot(factory, RELEASE);
            release_factory(factory); // finally: the factory is always released
            found
        }
    }

    pub(super) fn cached() -> &'static [Adapter] {
        ADAPTERS.get_or_init(enumerate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Upstream docstring property: Task Manager's "GPU memory" for an adapter is
    // DXGI's dedicated video memory plus shared system memory.
    #[test]
    fn memory_bytes_is_dedicated_plus_shared() {
        // An integrated GPU has almost no dedicated memory: its shared allowance
        // is its real pool (the docstring's Intel Arc B390 on a 31.5 GB machine
        // gets 18 GB).
        let integrated = Adapter {
            description: "Intel(R) Arc(TM) B Graphics".to_string(),
            vendor_id: 0x8086,
            dedicated_bytes: 0,
            shared_bytes: 18 * 1024 * 1024 * 1024,
            software: false,
        };
        assert_eq!(
            integrated.memory_bytes(),
            integrated.dedicated_bytes + integrated.shared_bytes
        );
        assert_eq!(integrated.memory_bytes(), 18 * 1024 * 1024 * 1024);

        let discrete = Adapter {
            description: "NVIDIA GeForce RTX 4070".to_string(),
            vendor_id: 0x10DE,
            dedicated_bytes: 12 * 1024 * 1024 * 1024,
            shared_bytes: 8 * 1024 * 1024 * 1024,
            software: false,
        };
        assert_eq!(discrete.memory_bytes(), 20 * 1024 * 1024 * 1024);
    }

    // functools.cache: every call returns the same snapshot.
    #[test]
    fn repeated_calls_return_the_same_cached_snapshot() {
        let first = windows_gpu_adapters();
        let second = windows_gpu_adapters();
        assert_eq!(first, second);
    }

    // Upstream tests/hermes_platform/test_gpu_adapters.py::
    // test_dxgi_answers_empty_off_windows (marked "not windows").
    #[cfg(not(windows))]
    #[test]
    fn dxgi_answers_empty_off_windows() {
        assert!(windows_gpu_adapters().is_empty());
    }

    // Upstream tests/hermes_platform/test_gpu_adapters.py::
    // test_dxgi_lists_this_machines_adapters (marked "windows"): DXGI lists the
    // machine's adapters live. Upstream's `dedicated_bytes >= 0` half is
    // structural in u64, so the shared-bytes half carries the assertion here.
    #[cfg(windows)]
    #[test]
    fn dxgi_lists_this_machines_adapters() {
        let found = windows_gpu_adapters();
        assert!(
            !found.is_empty(),
            "DXGI lists at least Microsoft's software adapter"
        );
        assert!(found.iter().any(|a| a.software));
        assert!(found.iter().all(|a| a.shared_bytes > 0));
    }

    // The Description decode stops at the first NUL, like ctypes' `c_wchar * 128`
    // conversion, and ignores trailing junk after the terminator.
    #[cfg(windows)]
    #[test]
    fn description_stops_at_first_nul_like_ctypes() {
        use super::dxgi::description_string;
        let mut chars = [0u16; 128];
        for (slot, unit) in "AMD Radeon RX 7900 XTX".encode_utf16().enumerate() {
            chars[slot] = unit;
        }
        chars[23] = u16::from(b'J'); // junk after the terminator
        assert_eq!(description_string(&chars), "AMD Radeon RX 7900 XTX");
        assert_eq!(description_string(&[0u16; 128]), "");
    }
}
