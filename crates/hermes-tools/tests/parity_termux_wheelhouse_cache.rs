//! Parity oracles for `scripts/termux/wheelhouse_cache.py` @ a6d60ed.
//!
//! Upstream ships no dedicated test for this script; the contracts below are
//! derived line-by-line from the 105-line source: identity hashing,
//! manifest write shape, and every `is_usable` rejection. Real temp dirs and
//! files are used throughout.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use hermes_tools::termux_wheelhouse_cache::{
    build_identity, is_usable, is_valid_commit, write_manifest, IDENTITY_FILES, SCHEMA_VERSION,
};

fn write_file(path: &Path, content: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn make_repo(dir: &Path) -> PathBuf {
    let repo = dir.join("repo");
    for (i, name) in IDENTITY_FILES.iter().enumerate() {
        write_file(&repo.join(name), format!("content-{i}").as_bytes());
    }
    repo
}

fn make_payload(dir: &Path, wheels: &[(&str, &[u8])]) -> PathBuf {
    let payload = dir.join("payload");
    fs::create_dir_all(payload.join("wheelhouse")).unwrap();
    fs::create_dir_all(payload.join(".work")).unwrap();
    write_file(&payload.join(".work/resolved.txt"), b"resolved");
    write_file(&payload.join(".work/build_set.txt"), b"build-set");
    for (name, content) in wheels {
        write_file(&payload.join("wheelhouse").join(name), content);
    }
    payload
}

fn identity_for(repo: &Path) -> BTreeMap<String, String> {
    build_identity(repo, "local", "android_24_arm64", "cp311").unwrap()
}

fn metadata_tag() -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("tag".to_string(), String::new());
    m.insert("platformTag".to_string(), "android_24_arm64".to_string());
    m.insert("pythonAbi".to_string(), "cp311".to_string());
    m
}

#[test]
fn identity_hashes_every_listed_file() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());
    let identity = identity_for(&repo);
    assert_eq!(identity.get("builder").unwrap(), "local");
    assert_eq!(identity.get("platformTag").unwrap(), "android_24_arm64");
    assert_eq!(identity.get("pythonAbi").unwrap(), "cp311");
    assert_eq!(identity.len(), IDENTITY_FILES.len() + 3);
    for name in IDENTITY_FILES {
        let expected = hermes_tools::termux_wheelhouse_cache::sha256_file(&repo.join(name)).unwrap();
        assert_eq!(identity.get(name).unwrap(), &expected, "file {name}");
    }
}

#[test]
fn write_then_usable_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());
    let payload = make_payload(dir.path(), &[("a-1-py3-none-any.whl", b"wheel-a")]);
    let identity = identity_for(&repo);
    write_manifest(&payload, &identity, &metadata_tag()).unwrap();
    assert!(is_usable(&payload, &identity));
    let index: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(payload.join("index.json")).unwrap()).unwrap();
    assert_eq!(index["schemaVersion"], SCHEMA_VERSION);
    assert_eq!(index["wheels"].as_array().unwrap().len(), 1);
    let sums = fs::read_to_string(payload.join("SHA256SUMS")).unwrap();
    assert!(sums.ends_with(".whl\n"));
    assert_eq!(sums.matches("  ").count(), 1);
}

#[test]
fn empty_wheelhouse_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());
    let payload = make_payload(dir.path(), &[]);
    let identity = identity_for(&repo);
    let err = write_manifest(&payload, &identity, &metadata_tag()).unwrap_err();
    assert_eq!(err.to_string(), "cannot cache an empty wheelhouse");
}

#[test]
fn tampered_wheel_fails() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());
    let payload = make_payload(dir.path(), &[("a-1-py3-none-any.whl", b"wheel-a")]);
    let identity = identity_for(&repo);
    write_manifest(&payload, &identity, &metadata_tag()).unwrap();
    write_file(
        &payload.join("wheelhouse/a-1-py3-none-any.whl"),
        b"tampered",
    );
    assert!(!is_usable(&payload, &identity));
}

#[test]
fn wrong_identity_fails() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());
    let payload = make_payload(dir.path(), &[("a-1-py3-none-any.whl", b"wheel-a")]);
    let identity = identity_for(&repo);
    write_manifest(&payload, &identity, &metadata_tag()).unwrap();
    let mut other = identity.clone();
    other.insert("builder".to_string(), "someone-else".to_string());
    assert!(!is_usable(&payload, &other));
}

#[test]
fn schema_version_mismatch_fails() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());
    let payload = make_payload(dir.path(), &[("a-1-py3-none-any.whl", b"wheel-a")]);
    let identity = identity_for(&repo);
    write_manifest(&payload, &identity, &metadata_tag()).unwrap();
    let mut index: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(payload.join("index.json")).unwrap()).unwrap();
    index["schemaVersion"] = serde_json::Value::from(1);
    fs::write(
        payload.join("index.json"),
        serde_json::to_string_pretty(&index).unwrap() + "\n",
    )
    .unwrap();
    assert!(!is_usable(&payload, &identity));
}

#[test]
fn duplicate_wheel_entries_fail() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());
    let payload = make_payload(dir.path(), &[("a-1-py3-none-any.whl", b"wheel-a")]);
    let identity = identity_for(&repo);
    write_manifest(&payload, &identity, &metadata_tag()).unwrap();
    let mut index: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(payload.join("index.json")).unwrap()).unwrap();
    let first = index["wheels"][0].clone();
    index["wheels"].as_array_mut().unwrap().push(first);
    fs::write(
        payload.join("index.json"),
        serde_json::to_string_pretty(&index).unwrap() + "\n",
    )
    .unwrap();
    assert!(!is_usable(&payload, &identity));
}

#[test]
fn traversal_name_fails() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());
    let payload = make_payload(
        dir.path(),
        &[
            ("a-1-py3-none-any.whl", b"wheel-a"),
            ("b-1-py3-none-any.whl", b"wheel-b"),
        ],
    );
    let identity = identity_for(&repo);
    write_manifest(&payload, &identity, &metadata_tag()).unwrap();
    let mut index: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(payload.join("index.json")).unwrap()).unwrap();
    index["wheels"][0]["name"] = serde_json::Value::String("../evil.whl".to_string());
    fs::write(
        payload.join("index.json"),
        serde_json::to_string_pretty(&index).unwrap() + "\n",
    )
    .unwrap();
    assert!(!is_usable(&payload, &identity));
}

#[test]
fn bom_prefixed_index_stays_usable() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());
    let payload = make_payload(dir.path(), &[("a-1-py3-none-any.whl", b"wheel-a")]);
    let identity = identity_for(&repo);
    write_manifest(&payload, &identity, &metadata_tag()).unwrap();
    let raw = fs::read(payload.join("index.json")).unwrap();
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(&raw);
    fs::write(payload.join("index.json"), bom).unwrap();
    assert!(is_usable(&payload, &identity));
}

#[test]
fn commit_gate_matches_upstream_regex() {
    assert!(is_valid_commit(&"a".repeat(40)));
    assert!(is_valid_commit("0123456789abcdef0123456789abcdef01234567"));
    assert!(!is_valid_commit(""));
    assert!(!is_valid_commit(&"a".repeat(39)));
    assert!(!is_valid_commit(&"a".repeat(41)));
    assert!(!is_valid_commit("ABCDEF0123456789ABCDEF0123456789ABCDEF01"));
    assert!(!is_valid_commit("g0123456789abcdef0123456789abcdef0123456"));
}
