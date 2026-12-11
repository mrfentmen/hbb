//! Parity oracles for `scripts/releases/semver.py` @ a6d60ed.
//!
//! Upstream has no dedicated test module for these helpers; the observable
//! contract lives in the callers and their tests:
//! `tests/scripts/test_release_darwin.py::test_semver_grammar_rejects_non_release_versions`,
//! `tests/scripts/test_release_version_from_ref.py::test_canary_compares_equal_to_its_stable`,
//! `tests/scripts/test_release_tags.py::test_every_stable_selector_rejects_legacy_calver_tags`,
//! `tests/scripts/test_termux_deb_version.py::test_canary_shape_matches_the_stable_shape_on_every_component`.

use hermes_tools::semver::{
    compare, is_canary_version, is_release_version, is_stable_version, is_valid_version,
    SemverError,
};
use std::cmp::Ordering;

// test_release_darwin.py: valid stable and canary identities.
#[test]
fn stable_and_canary_identities_are_valid() {
    assert!(is_valid_version("0.28.0"));
    assert!(is_valid_version("0.28.0+canary.20260904T101010Z"));
    assert!(is_release_version("1.9.15+canary.20260916T120000Z"));
}

// test_release_darwin.py: non-release shapes rejected.
#[test]
fn non_release_shapes_are_invalid() {
    for version in [
        "0.28",
        "2026.7.20",
        "0.28.0-beta.1",
        "1.01.0",
        "01.2.3",
        "1000.0.0",
        "v1.2.3",
        "1.2",
        "1.2.3.4",
        "",
        "1.2.x",
        "1.0.0-canary.20260921000000",
    ] {
        assert!(!is_valid_version(version), "{version}");
        assert!(!is_release_version(version), "{version}");
        assert!(!is_stable_version(version), "{version}");
    }
}

// test_release_tags.py: legacy CalVer and malformed tags never pass a stable
// admission path; v999.0.0 (three-digit major cap) still passes.
#[test]
fn stable_grammar_caps_major_and_rejects_calver() {
    assert!(is_stable_version("1.0.0"));
    assert!(is_stable_version("999.0.0"));
    assert!(is_stable_version("0.0.0"));
    for version in ["2026.9.21", "1000.0.0", "1.01.0", "-1.2.3"] {
        assert!(!is_stable_version(version), "{version}");
        assert!(!is_valid_version(version), "{version}");
    }
}

// test_termux_deb_version.py: canary accepted exactly when its stable core is.
#[test]
fn canary_matches_stable_shape_on_every_component() {
    assert!(is_canary_version("1.9.15+canary.20260916T120000Z"));
    assert!(!is_canary_version("2026.9.15+canary.20260916T120000Z"));
    assert!(!is_canary_version("1.9.15-canary.20260916120000"));
    assert!(!is_canary_version("1.9.15+canary.19990101T000000Z"));
    assert!(!is_canary_version("1.9.15+canary.20260916T120000"));
    assert!(!is_canary_version("01.2.3+canary.20260916T120000Z"));
    assert!(!is_canary_version("0.28.0"));
    assert!(!is_stable_version("0.28.0+canary.20260904T101010Z"));
}

// Uppercase or padded stamps are not the canonical identity.
#[test]
fn canary_identity_is_exact() {
    assert!(!is_canary_version("0.28.0+CANARY.20260904T101010Z"));
    assert!(!is_canary_version("0.28.0+canary.20260904T101010Z "));
}

// test_release_version_from_ref.py + test_release_darwin.py: build metadata
// never affects the order; numeric parts compare numerically, not lexically.
#[test]
fn compare_ignores_build_metadata() {
    assert_eq!(
        compare("0.21.4+canary.20260922T001400Z", "0.21.4"),
        Ok(Ordering::Equal)
    );
    assert_eq!(
        compare(
            "0.28.0+canary.20260904T101010Z",
            "0.28.0+canary.20260904T101011Z"
        ),
        Ok(Ordering::Equal)
    );
    assert_eq!(compare("0.28.0", "0.27.9"), Ok(Ordering::Greater));
    assert_eq!(compare("0.27.9", "0.28.0"), Ok(Ordering::Less));
    assert_eq!(compare("0.9.0", "0.21.0"), Ok(Ordering::Less));
    assert_eq!(compare("2.0.0", "10.0.0"), Ok(Ordering::Less));
}

// test_release_tags.py / test_release_darwin.py: anything outside the release
// grammar fails loudly instead of guessing an order.
#[test]
fn compare_rejects_non_release_versions() {
    assert_eq!(
        compare("1.0.0", "2026.9.21"),
        Err(SemverError::InvalidVersions {
            a: "1.0.0".to_string(),
            b: "2026.9.21".to_string(),
        })
    );
    assert!(compare("nonsense", "0.28.0").is_err());
    assert!(compare("0.28.0", "nonsense").is_err());
    let err = compare("nonsense", "0.28.0").unwrap_err();
    assert_eq!(
        err.to_string(),
        "invalid release version(s): 'nonsense', '0.28.0'"
    );
}
