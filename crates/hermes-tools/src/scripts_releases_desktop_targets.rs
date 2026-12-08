//! The native desktop packages a release builds, defined once.
//!
//! PARITY: `scripts/releases/desktop_targets.py` @ a6d60ed (14 LOC, whole
//! module). A target is an (electron platform, arch) pair. Every other
//! spelling derives from it: the build leg and handoff name
//! `<platform>-<arch>`, and the manifest row platform (`macos` / `windows`).
//! Intel macOS (darwin-x64) is not built.
//!
//! No divergences: pure data. Derivation order matches upstream — `TARGETS`
//! first, then the `MANIFEST_PLATFORM` mapping, then `MANIFEST_TARGETS` mapped
//! from `TARGETS`, then `NATIVE_LEGS` (one leg per target plus the universal
//! Windows bundle assembled from both arches).

/// (electron platform, arch) pairs a release builds.
pub const TARGETS: [(&str, &str); 3] =
    [("darwin", "arm64"), ("win32", "arm64"), ("win32", "x64")];

/// Electron platform to manifest row platform.
pub const MANIFEST_PLATFORM: [(&str, &str); 2] =
    [("darwin", "macos"), ("win32", "windows")];

/// Manifest rows: `TARGETS` with the platform respelled as macos/windows.
pub const MANIFEST_TARGETS: [(&str, &str); 3] =
    [("macos", "arm64"), ("windows", "arm64"), ("windows", "x64")];

/// One staged handoff per target, plus the universal Windows bundle.
pub const NATIVE_LEGS: [&str; 4] =
    ["darwin-arm64", "win32-arm64", "win32-x64", "windows-universal"];

/// Upstream `MANIFEST_PLATFORM[platform]`; `None` where Python raises `KeyError`.
pub fn manifest_platform(platform: &str) -> Option<&'static str> {
    MANIFEST_PLATFORM
        .iter()
        .find(|(electron, _)| *electron == platform)
        .map(|(_, manifest)| *manifest)
}
