//! PCI display controllers on macOS, read from the IOKit registry.
//!
//! Intel Macs name their GPU vendors here; Apple silicon has no PCI display
//! controller. Read through FFI without environment-variable input or subprocesses.
//!
//! PARITY: `hermes_platform/host/darwin_pci.py` @ a6d60ed — 1:1 for observable
//! behavior.
//!
//! - [`display_vendor_ids`] returns the 4-hex PCI vendor ids of every
//!   `IOPCIDevice` whose `class-code` base class is `0x03` (display
//!   controller), scanning at most 256 entries in registry-iterator order; an
//!   unreadable vendor id appends `""` (the device still counts).
//! - `Ok(None)` is upstream's `None` return: `IOServiceGetMatchingServices`
//!   reported a kernel error. `Err(…)` is upstream's exception path (library
//!   load, unreadable CFData); the `facts.gpu_class` caller maps both to
//!   `unknown`.
//!
//! Intentional divergences (per the porting rules):
//!
//! - Upstream loads the frameworks at call time through `ctypes` and raises
//!   `OSError` when absent; this port links `IOKit`/`CoreFoundation` at build
//!   time, so absence fails at link time. Off-macOS builds return
//!   `Err(DarwinPciError::LibraryUnavailable)` to keep upstream's "the call
//!   fails off macOS" observable behavior.
//! - Upstream `_data_int` builds an unbounded Python integer via
//!   `int.from_bytes(bytes, "little")`; this port keeps the raw little-endian
//!   bytes and indexes them exactly where upstream shifts/masks the integer,
//!   so per-entry decisions are identical for every data length. The inline
//!   per-entry decision is factored into `entry_vendor` for cross-platform
//!   parity tests (structural only).
//! - A non-empty CFData with a null byte pointer or a negative length is
//!   impossible for valid CFData; upstream's `ctypes.string_at` would read
//!   undefined memory there, this port fails closed with
//!   [`DarwinPciError::UnreadableData`].
//! - A null `CFString` property key (allocation failure) is skipped at
//!   release; upstream would hand it to `CFRelease`.

use thiserror::Error;

#[cfg(target_os = "macos")]
use core::ffi::c_void;

/// `kCFStringEncodingUTF8`.
#[cfg(any(target_os = "macos", test))]
const UTF8: u32 = 0x08000100;
/// PCI base class: display controller.
#[cfg(any(target_os = "macos", test))]
const DISPLAY_CLASS: u8 = 0x03;
/// Upstream `_MAX_DEVICES`: the scan stops after this many matching services.
#[cfg(any(target_os = "macos", test))]
const MAX_DEVICES: usize = 256;

/// Upstream exception paths of `display_vendor_ids()`.
#[derive(Debug, Error)]
pub enum DarwinPciError {
    /// IOKit/CoreFoundation cannot be reached. Upstream raises `OSError` from
    /// `ctypes.CDLL` when the libraries are missing (always off macOS).
    #[error("IOKit/CoreFoundation unavailable: {0}")]
    LibraryUnavailable(String),
    /// A non-empty `CFData` property exposed a null byte pointer or a
    /// negative length; upstream's `ctypes.string_at` raises for the same
    /// input.
    #[error("unreadable CFData bytes")]
    UnreadableData,
}

/// Hex PCI vendor ids of every display controller, or `Ok(None)` when
/// `IOServiceGetMatchingServices` fails (upstream returns `None`).
pub fn display_vendor_ids() -> Result<Option<Vec<String>>, DarwinPciError> {
    display_vendor_ids_impl()
}

/// Platform dispatch: the IOKit body on macOS, upstream's failure path off it.
#[cfg(target_os = "macos")]
fn display_vendor_ids_impl() -> Result<Option<Vec<String>>, DarwinPciError> {
    display_vendor_ids_darwin()
}

#[cfg(not(target_os = "macos"))]
fn display_vendor_ids_impl() -> Result<Option<Vec<String>>, DarwinPciError> {
    Err(DarwinPciError::LibraryUnavailable(String::from(
        "IOKit/CoreFoundation are macOS frameworks",
    )))
}

/// The macOS body: upstream `display_vendor_ids` verbatim.
#[cfg(target_os = "macos")]
fn display_vendor_ids_darwin() -> Result<Option<Vec<String>>, DarwinPciError> {
    // The matching dictionary is consumed by the call; port 0 is kIOMainPortDefault.
    let matching = unsafe { ffi::IOServiceMatching(c"IOPCIDevice".as_ptr()) };
    let mut iterator: u32 = 0;
    if unsafe { ffi::IOServiceGetMatchingServices(0, matching, &mut iterator) } != 0 {
        return Ok(None);
    }
    let key_class_code = unsafe {
        ffi::CFStringCreateWithCString(std::ptr::null(), c"class-code".as_ptr(), UTF8)
    };
    let key_vendor_id = unsafe {
        ffi::CFStringCreateWithCString(std::ptr::null(), c"vendor-id".as_ptr(), UTF8)
    };
    let mut vendors: Vec<String> = Vec::new();
    let mut error: Option<DarwinPciError> = None;
    for _ in 0..MAX_DEVICES {
        let entry = unsafe { ffi::IOIteratorNext(iterator) };
        if entry == 0 {
            break;
        }
        match read_entry(entry, key_class_code, key_vendor_id) {
            Ok((class_code, vendor_id)) => {
                if let Some(vendor) = entry_vendor(class_code.as_deref(), vendor_id.as_deref()) {
                    vendors.push(vendor);
                }
            }
            // Upstream: the exception escapes the loop; the finally block then
            // releases the iterator and the key strings.
            Err(err) => {
                error = Some(err);
                break;
            }
        }
    }
    // Upstream finally: release the iterator and both property-key strings.
    unsafe { ffi::IOObjectRelease(iterator) };
    if !key_class_code.is_null() {
        unsafe { ffi::CFRelease(key_class_code) };
    }
    if !key_vendor_id.is_null() {
        unsafe { ffi::CFRelease(key_vendor_id) };
    }
    match error {
        Some(err) => Err(err),
        None => Ok(Some(vendors)),
    }
}

/// Upstream per-entry read result: raw little-endian `(class-code, vendor-id)`.
#[cfg(target_os = "macos")]
type EntryData = (Option<Vec<u8>>, Option<Vec<u8>>);

/// Upstream dict comprehension: fetch `class-code` first, then `vendor-id`;
/// an error in the first read skips the second fetch. The entry is released
/// on every path (upstream `try/finally`).
#[cfg(target_os = "macos")]
fn read_entry(
    entry: u32,
    key_class_code: *mut c_void,
    key_vendor_id: *mut c_void,
) -> Result<EntryData, DarwinPciError> {
    let class_code = data_int(unsafe {
        ffi::IORegistryEntryCreateCFProperty(entry, key_class_code, std::ptr::null(), 0)
    });
    let vendor_id = match &class_code {
        Ok(_) => data_int(unsafe {
            ffi::IORegistryEntryCreateCFProperty(entry, key_vendor_id, std::ptr::null(), 0)
        }),
        Err(_) => Ok(None),
    };
    unsafe { ffi::IOObjectRelease(entry) };
    Ok((class_code?, vendor_id?))
}

/// Upstream `_data_int`: little-endian integer from a CFData property, or
/// `None` for a missing or non-data value. The unbounded Python integer is
/// kept as its raw little-endian bytes; consumers index them exactly where
/// upstream shifts/masks.
#[cfg(target_os = "macos")]
fn data_int(property_ref: *mut c_void) -> Result<Option<Vec<u8>>, DarwinPciError> {
    if property_ref.is_null() {
        return Ok(None);
    }
    // Upstream releases the reference in a finally block on every path.
    let read = if unsafe { ffi::CFGetTypeID(property_ref) } != unsafe { ffi::CFDataGetTypeID() } {
        Ok(None)
    } else {
        let size = unsafe { ffi::CFDataGetLength(property_ref) };
        match usize::try_from(size) {
            // Upstream: falsy size (0) → None.
            Ok(0) => Ok(None),
            // Upstream: ctypes.string_at raises on a null buffer; a negative
            // size is unreachable for valid CFData.
            Ok(len) => {
                let bytes = unsafe { ffi::CFDataGetBytePtr(property_ref) };
                if bytes.is_null() {
                    Err(DarwinPciError::UnreadableData)
                } else {
                    Ok(Some(
                        unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec(),
                    ))
                }
            }
            Err(_) => Err(DarwinPciError::UnreadableData),
        }
    };
    unsafe { ffi::CFRelease(property_ref) };
    read
}

/// Upstream per-entry decision: `class-code` present with base class
/// `DISPLAY_CLASS` → append the 4-hex vendor id, `""` when the vendor id is
/// unreadable. `None` = device skipped.
#[cfg(any(target_os = "macos", test))]
fn entry_vendor(class_code: Option<&[u8]>, vendor_id: Option<&[u8]>) -> Option<String> {
    let class_code = class_code?;
    if !is_display_class(class_code) {
        return None;
    }
    Some(match vendor_id {
        Some(bytes) => vendor_low16_hex(bytes),
        None => String::new(),
    })
}

/// `class-code >> 16 == DISPLAY_CLASS` on the little-endian integer: the byte
/// at index 2 is the base class and every byte above it is zero.
#[cfg(any(target_os = "macos", test))]
fn is_display_class(class_code: &[u8]) -> bool {
    class_code.get(2) == Some(&DISPLAY_CLASS) && class_code[3..].iter().all(|&byte| byte == 0)
}

/// `f"{vendor_id & 0xFFFF:04x}"` on the little-endian integer: the low two
/// bytes, zero-padded to four hex digits.
#[cfg(any(target_os = "macos", test))]
fn vendor_low16_hex(vendor_id: &[u8]) -> String {
    let low = u16::from(vendor_id.first().copied().unwrap_or(0))
        | (u16::from(vendor_id.get(1).copied().unwrap_or(0)) << 8);
    format!("{low:04x}")
}

/// The bound IOKit/CoreFoundation functions; upstream `_bind` declares these
/// signatures for ctypes.
#[cfg(target_os = "macos")]
mod ffi {
    use core::ffi::{c_char, c_long, c_ulong, c_void};

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        pub fn IOServiceMatching(name: *const c_char) -> *mut c_void;
        pub fn IOServiceGetMatchingServices(
            main_port: u32,
            matching: *mut c_void,
            existing: *mut u32,
        ) -> i32;
        pub fn IOIteratorNext(iterator: u32) -> u32;
        pub fn IORegistryEntryCreateCFProperty(
            entry: u32,
            key: *const c_void,
            allocator: *const c_void,
            options: u32,
        ) -> *mut c_void;
        pub fn IOObjectRelease(object: u32) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        pub fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> *mut c_void;
        pub fn CFGetTypeID(cf: *const c_void) -> c_ulong;
        pub fn CFDataGetTypeID() -> c_ulong;
        pub fn CFDataGetLength(the_data: *const c_void) -> c_long;
        pub fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
        pub fn CFRelease(cf: *const c_void);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_upstream() {
        assert_eq!(UTF8, 0x08000100); // kCFStringEncodingUTF8
        assert_eq!(DISPLAY_CLASS, 0x03); // PCI base class: display controller
        assert_eq!(MAX_DEVICES, 256); // upstream _MAX_DEVICES
    }

    #[test]
    fn display_class_matches_upstream_integer_shift() {
        // Upstream: int.from_bytes(data, "little") >> 16 == 0x03.
        assert!(is_display_class(&[0x00, 0x00, 0x03, 0x00])); // 0x00030000
        assert!(is_display_class(&[0x00, 0x00, 0x03])); // 0x000300, 3-byte register
        assert!(!is_display_class(&[0x00, 0x00, 0x02, 0x00])); // 0x00020000 >> 16 == 2
        assert!(!is_display_class(&[0x00, 0x00, 0x03, 0x01])); // 0x01030000 >> 16 != 3
        assert!(!is_display_class(&[0x03, 0x00])); // 0x0003 >> 16 == 0
        assert!(!is_display_class(&[])); // empty data reads as None upstream
    }

    #[test]
    fn vendor_ids_format_like_upstream_04x() {
        assert_eq!(vendor_low16_hex(&[0x86, 0x80, 0x00, 0x00]), "8086");
        assert_eq!(vendor_low16_hex(&[0x42, 0x00]), "0042"); // zero-padded
        assert_eq!(vendor_low16_hex(&[0xab]), "00ab"); // 1-byte data pads the high byte
        assert_eq!(vendor_low16_hex(&[0xde, 0x10, 0xff, 0xff]), "10de"); // low 16 bits only
    }

    #[test]
    fn unreadable_vendor_id_keeps_the_device_with_an_empty_id() {
        // Upstream appends "" when vendor-id cannot be read;
        // facts.classify_gpu_vendors maps a list of only empty ids to "unknown".
        assert_eq!(
            entry_vendor(Some(&[0x00, 0x00, 0x03, 0x00][..]), None),
            Some(String::new())
        );
    }

    #[test]
    fn missing_class_code_skips_the_device() {
        assert_eq!(entry_vendor(None, Some(&[0x86, 0x80][..])), None);
        assert_eq!(entry_vendor(None, None), None);
        assert_eq!(
            entry_vendor(Some(&[0x00, 0x00, 0x0c, 0x00][..]), Some(&[0x86, 0x80][..])),
            None
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn darwin_registry_read_is_ok() {
        // Real IOKit walk; smoke parity for the FFI signatures. Apple silicon
        // has no PCI display controller → Ok(Some([])).
        let vendors = display_vendor_ids().expect("IOKit loads on macOS");
        assert!(vendors.is_some());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn off_macos_the_registry_cannot_be_read() {
        // Upstream raises before any registry work when IOKit is absent.
        assert!(matches!(
            display_vendor_ids(),
            Err(DarwinPciError::LibraryUnavailable(_))
        ));
    }
}
