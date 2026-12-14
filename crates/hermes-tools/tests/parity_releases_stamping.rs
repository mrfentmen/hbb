//! Parity oracles for `scripts/releases/stamping.py` @ a6d60ed.
//! Upstream tests: `tests/scripts/test_version_stamping.py` (2 tests) pins
//! that only the three external builder inputs change, inert Python/npm
//! metadata stays byte-identical, and a drifted Tauri config raises
//! `ValueError` naming `Tauri config`.
//!
//! This port mirrors both upstream tests against real temp trees, plus
//! newline/BOM preservation, missing-input noops, and bootstrap mismatch
//! contents. No live services; temp dirs only.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use hermes_tools::releases_stamping::{
    cargo_manifest_path, cargo_package_version_of, nix_package_path, stamp, stamp_cargo_text,
    stamp_nix_text, stamp_tauri_text, tauri_config_path, tauri_version_of,
    validate_bootstrap_version, StampError,
};

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Mirror of upstream `_tree`: inert Python/npm metadata plus the three
/// external builder inputs, all starting at `0.0.0` (installer Cargo lock at
/// `0.21.1` to prove it is never rewritten).
fn seed_tree(root: &Path) {
    write(
        &root.join("hermes_cli/__init__.py"),
        "__release_date__ = \"2026.1.1\"\n",
    );
    write(&root.join("pyproject.toml"), "version = \"0.0.0\"\n");
    write(
        &root.join("apps/desktop/package.json"),
        "{\"version\": \"0.0.0\"}\n",
    );
    write(
        &root.join("pnpm-lock.yaml"),
        "lockfileVersion: '9.0'\nimporters:\n  apps/desktop: {}\n  apps/bootstrap-installer: {}\n",
    );
    write(
        &root.join("uv.lock"),
        "[[package]]\nname = \"hermes-agent\"\nversion = \"0.0.0\"\n[[package]]\nname = \"other\"\nversion = \"0.0.0\"\n",
    );
    write(
        &root.join("apps/bootstrap-installer/package.json"),
        "{\"name\": \"x\", \"version\": \"0.0.0\"}\n",
    );
    write(
        &root.join("apps/bootstrap-installer/src-tauri/Cargo.lock"),
        "[[package]]\nname = \"bootstrap-installer\"\nversion = \"0.21.1\"\n",
    );
    write(
        &nix_package_path(root),
        "{\n  version ? \"0.0.0\",\n}: version\n",
    );
    write(
        &tauri_config_path(root),
        "{\"productName\": \"Hermes\", \"version\": \"0.0.0\"}\n",
    );
    write(
        &cargo_manifest_path(root),
        "[package]\nversion = \"0.0.0\"\n",
    );
}

fn inert_paths(root: &Path) -> Vec<PathBuf> {
    vec![
        root.join("hermes_cli/__init__.py"),
        root.join("pyproject.toml"),
        root.join("uv.lock"),
        root.join("apps/desktop/package.json"),
        root.join("pnpm-lock.yaml"),
        root.join("apps/bootstrap-installer/package.json"),
        root.join("apps/bootstrap-installer/src-tauri/Cargo.lock"),
    ]
}

#[test]
fn stamping_only_writes_external_builder_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let build = tmp.path().join("build");
    fs::create_dir_all(&build).unwrap();
    seed_tree(&build);
    let before: Vec<(PathBuf, Vec<u8>)> = inert_paths(&build)
        .iter()
        .map(|p| (p.clone(), fs::read(p).unwrap()))
        .collect();

    let written = stamp(&build, "0.21.5").expect("stamp succeeds");

    assert!(!build.join("hermes_cli/_version.py").exists());
    for (path, bytes) in &before {
        assert_eq!(&fs::read(path).unwrap(), bytes, "inert {path:?} changed");
    }
    assert!(
        fs::read_to_string(nix_package_path(&build))
            .unwrap()
            .contains("version ? \"0.21.5\"")
    );
    let tauri = tauri_config_path(&build);
    let cargo = cargo_manifest_path(&build);
    let tauri_value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&tauri).unwrap()).unwrap();
    assert_eq!(tauri_value.get("version").and_then(|v| v.as_str()), Some("0.21.5"));
    assert!(fs::read_to_string(&cargo).unwrap().contains("version = \"0.21.5\""));
    let got: HashSet<PathBuf> = written.into_iter().collect();
    let want: HashSet<PathBuf> = [
        nix_package_path(&build),
        tauri.clone(),
        cargo.clone(),
    ]
    .into_iter()
    .collect();
    assert_eq!(got, want);

    // Upstream second half: drift the Tauri config, validation names it.
    fs::write(&tauri, "{\"version\": \"0.0.0\"}\n").unwrap();
    let err = validate_bootstrap_version(&build, "0.21.5").expect_err("drift must fail");
    let msg = err.to_string();
    assert!(msg.contains("Tauri config"), "message names Tauri config: {msg}");
    assert!(msg.contains("0.21.5"), "message names expected version: {msg}");
    match err {
        StampError::BootstrapMismatch { tauri, cargo, expected, .. } => {
            assert_eq!(expected, "0.21.5");
            assert_eq!(tauri.as_deref(), Some("0.0.0"));
            assert_eq!(cargo.as_deref(), Some("0.21.5"));
        }
        other => panic!("expected BootstrapMismatch, got {other:?}"),
    }
}

#[test]
fn stamping_payload_snapshot_without_external_inputs_is_noop() {
    let tmp = tempfile::tempdir().unwrap();
    seed_tree(tmp.path());
    fs::remove_dir_all(tmp.path().join("apps")).unwrap();
    fs::remove_dir_all(tmp.path().join("nix")).unwrap();

    let before = fs::read(tmp.path().join("pyproject.toml")).unwrap();
    let written = stamp(tmp.path(), "0.21.5").expect("noop stamp succeeds");
    assert!(written.is_empty());
    assert_eq!(fs::read(tmp.path().join("pyproject.toml")).unwrap(), before);
}

#[test]
fn validate_passes_when_both_installer_inputs_match() {
    let tmp = tempfile::tempdir().unwrap();
    seed_tree(tmp.path());
    stamp(tmp.path(), "0.21.5").expect("stamp succeeds");
    validate_bootstrap_version(tmp.path(), "0.21.5").expect("matching versions validate");
}

#[test]
fn validate_names_cargo_drift() {
    let tmp = tempfile::tempdir().unwrap();
    seed_tree(tmp.path());
    stamp(tmp.path(), "0.21.5").expect("stamp succeeds");
    let cargo = cargo_manifest_path(tmp.path());
    fs::write(&cargo, "[package]\nversion = \"0.0.0\"\n").unwrap();
    let err = validate_bootstrap_version(tmp.path(), "0.21.5").expect_err("drift must fail");
    assert!(err.to_string().contains("Cargo package"));
}

#[test]
fn stamp_preserves_crlf_and_drops_bom() {
    let tmp = tempfile::tempdir().unwrap();
    let nix = nix_package_path(tmp.path());
    write(&nix, "{\n  version ? \"0.0.0\",\n}: version\n");
    // CRLF round-trip: content stamped, CRLF style kept.
    let lf = fs::read_to_string(&nix).unwrap();
    fs::write(&nix, lf.replace('\n', "\r\n").as_bytes()).unwrap();
    let written = stamp(tmp.path(), "0.21.5").expect("stamp succeeds");
    assert_eq!(written, vec![nix.clone()]);
    let out = fs::read(&nix).unwrap();
    assert!(out.windows(2).any(|w| w == b"\r\n"), "CRLF preserved");
    assert!(
        String::from_utf8_lossy(&out).contains("version ? \"0.21.5\""),
        "CRLF content stamped"
    );

    // BOM round-trip: BOM stripped on rewrite, content stamped.
    let mut bom_raw = vec![0xEF, 0xBB, 0xBF];
    bom_raw.extend_from_slice(b"{\n  version ? \"0.0.0\",\n}: version\n");
    fs::write(&nix, &bom_raw).unwrap();
    stamp(tmp.path(), "1.2.3").expect("BOM stamp succeeds");
    let out = fs::read(&nix).unwrap();
    assert!(!out.starts_with(&[0xEF, 0xBB, 0xBF]), "BOM dropped");
    assert!(String::from_utf8_lossy(&out).contains("version ? \"1.2.3\""));
}

#[test]
fn pure_text_helpers_replace_first_occurrence_only() {
    assert_eq!(
        stamp_nix_text("{\n  version ? \"0.0.0\",\n  version ? \"0.0.0\",\n}\n", "9.9.9"),
        "{\n  version ? \"9.9.9\",\n  version ? \"0.0.0\",\n}\n",
    );
    assert_eq!(
        stamp_tauri_text("{\"version\": \"0.0.0\", \"nested\": {\"version\": \"0.0.0\"}}", "9.9.9"),
        "{\"version\": \"9.9.9\", \"nested\": {\"version\": \"0.0.0\"}}",
    );
    assert_eq!(
        stamp_cargo_text("[package]\nversion = \"0.0.0\"\n[dev]\nversion = \"0.0.0\"\n", "9.9.9"),
        "[package]\nversion = \"9.9.9\"\n[dev]\nversion = \"0.0.0\"\n",
    );
    assert_eq!(tauri_version_of("{\"version\": \"1.2.3\"}"), Some("1.2.3".to_string()));
    assert_eq!(tauri_version_of("{\"other\": 1}"), None);
    assert_eq!(
        cargo_package_version_of("[package]\nname = \"x\"\nversion = \"1.2.3\"\n"),
        Some("1.2.3".to_string())
    );
    assert_eq!(
        cargo_package_version_of("[dependencies]\nversion = \"9.9.9\"\n"),
        None,
    );
}
