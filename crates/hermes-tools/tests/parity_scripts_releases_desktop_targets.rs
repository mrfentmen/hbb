//! Parity oracles for `scripts/releases/desktop_targets.py` @ a6d60ed.
//!
//! Upstream pins the observable contract in
//! `tests/scripts/test_release_lanes.py:42-45` (every desktop target has a
//! build lane: `{platform}/{arch}` for each `MANIFEST_TARGETS` row) and in
//! `tests/ci/test_channel_build_publication.py:59-63,106` (per-`TARGETS`
//! metadata keyed by `MANIFEST_PLATFORM[platform]`; the assembled manifest
//! covers exactly `set(TARGETS)`).

use hermes_tools::scripts_releases_desktop_targets::{
    MANIFEST_PLATFORM, MANIFEST_TARGETS, NATIVE_LEGS, TARGETS, manifest_platform,
};

#[test]
fn targets_are_exact_and_ordered() {
    assert_eq!(TARGETS, [("darwin", "arm64"), ("win32", "arm64"), ("win32", "x64")]);
    assert!(!TARGETS.contains(&("darwin", "x64")));
}

#[test]
fn manifest_platform_spelling() {
    assert_eq!(MANIFEST_PLATFORM, [("darwin", "macos"), ("win32", "windows")]);
    assert_eq!(manifest_platform("darwin"), Some("macos"));
    assert_eq!(manifest_platform("win32"), Some("windows"));
    assert_eq!(manifest_platform("linux"), None);
}

#[test]
fn manifest_targets_derive_from_targets_in_order() {
    let derived: Vec<(&str, &str)> = TARGETS
        .iter()
        .map(|(platform, arch)| {
            (
                manifest_platform(platform).expect("known electron platform"),
                *arch,
            )
        })
        .collect();
    assert_eq!(MANIFEST_TARGETS, derived.as_slice());
}

#[test]
fn native_legs_are_one_per_target_plus_universal() {
    let mut expected: Vec<String> = TARGETS
        .iter()
        .map(|(platform, arch)| format!("{platform}-{arch}"))
        .collect();
    expected.push("windows-universal".to_string());
    assert_eq!(NATIVE_LEGS, expected.as_slice());
    assert_eq!(NATIVE_LEGS.len(), TARGETS.len() + 1);
}
