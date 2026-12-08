// Tier: unit — mirrors the `hermes_cli/__init__.py` package contract at the
// pinned commit (the upstream `tests/hermes_cli/__init__.py` row is a package
// marker, not an oracle).

use std::fs;
use std::path::Path;

use hermes_cli::{install_version_at, RELEASE_DATE, VERSION};
use tempfile::tempdir;

const BOM_STAMP: &str = "\u{feff}{\"baseVersion\":\"2.0.0\"}";

fn write_stamp(dir: &Path, body: &str) {
    fs::write(dir.join("install-stamp.json"), body).unwrap();
}

#[test]
fn version_and_release_date_match_the_pinned_package() {
    assert_eq!(VERSION, "0.21.3");
    assert_eq!(RELEASE_DATE, "2026.9.24");
}

// PARITY: `__getattr__("__version__")` reads install-stamp.json's
// `baseVersion`, falling back to "0.0.0".
#[test]
fn install_version_reads_base_version_from_stamp() {
    let td = tempdir().unwrap();
    write_stamp(td.path(), r#"{"baseVersion":"1.2.3"}"#);
    assert_eq!(install_version_at(td.path()), "1.2.3");
}

#[test]
fn install_version_falls_back_to_zero_on_missing_or_bad_stamp() {
    let td = tempdir().unwrap();
    assert_eq!(install_version_at(td.path()), "0.0.0");

    write_stamp(td.path(), "not json");
    assert_eq!(install_version_at(td.path()), "0.0.0");

    write_stamp(td.path(), r#"{"baseVersion":""}"#);
    assert_eq!(install_version_at(td.path()), "0.0.0");
}

#[test]
fn install_version_strips_a_utf8_bom() {
    let td = tempdir().unwrap();
    write_stamp(td.path(), BOM_STAMP);
    assert_eq!(install_version_at(td.path()), "2.0.0");
}
