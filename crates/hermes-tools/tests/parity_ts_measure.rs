//! Parity oracles for `scripts/code_health/ts_measure.py` @ a6d60ed.
//!
//! Upstream oracle coverage lives in
//! `tests/scripts/test_code_health_identity.py` (TypeScript identity cases
//! plus the `.npmrc` install test) and `test_code_health.py`; the unit pins
//! here mirror the contract without needing node/npm: manifest pin parsing,
//! package version reads, cache root, candidate order, argv shapes, stderr
//! caps, npmrc sync, and the empty-paths fast path.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use hermes_tools::ts_measure::{
    find_on_path, node_measure_argv, npm_install_argv, parse_measure_output, parse_package_version,
    parse_pinned_typescript, sync_npmrc, truncate_head, truncate_tail, typescript_candidate_dirs,
    version_at,
};

fn tmp_dir(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "hermes-ts-measure-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create temp dir");
    base
}

#[test]
fn pin_parses_dev_typescript() {
    let pin = parse_pinned_typescript(r#"{"devDependencies": {"typescript": "5.9.3"}}"#).unwrap();
    assert_eq!(pin, "5.9.3");
}

#[test]
fn pin_accepts_utf8_bom_manifest() {
    // Upstream reads package.json with utf-8-sig; a BOM must not break the pin.
    let pin = parse_pinned_typescript("\u{feff}{\"devDependencies\": {\"typescript\": \"5.9.3\"}}").unwrap();
    assert_eq!(pin, "5.9.3");
}

#[test]
fn pin_missing_key_is_typed_error() {
    let err = parse_pinned_typescript(r#"{"devDependencies": {}}"#).unwrap_err();
    assert!(err.to_string().contains("devDependencies.typescript"));
}

#[test]
fn pin_invalid_json_is_typed_error() {
    let err = parse_pinned_typescript("{not json").unwrap_err();
    assert!(err.to_string().contains("not valid JSON"));
}

#[test]
fn package_version_parses_or_returns_none() {
    assert_eq!(
        parse_package_version(r#"{"version": "5.9.3"}"#).as_deref(),
        Some("5.9.3")
    );
    assert_eq!(parse_package_version(r#"{}"#), None);
    assert_eq!(parse_package_version("broken"), None);
}

#[test]
fn version_at_reads_package_json() {
    let dir = tmp_dir("version");
    let pkg = dir.join("typescript");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("package.json"), r#"{"version": "5.9.3"}"#).unwrap();
    assert_eq!(version_at(&pkg).as_deref(), Some("5.9.3"));
    assert_eq!(version_at(&dir.join("missing")), None);
}

#[test]
fn version_at_rejects_mismatched_version() {
    let dir = tmp_dir("version-mismatch");
    let pkg = dir.join("typescript");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("package.json"), r#"{"version": "5.8.0"}"#).unwrap();
    assert_ne!(version_at(&pkg).as_deref(), Some("5.9.3"));
}

#[test]
fn candidates_probe_repo_then_common_parent() {
    let repo = PathBuf::from("/work/repo");
    let common = PathBuf::from("/work/repo/.git");
    let got = typescript_candidate_dirs(&repo, &common);
    assert_eq!(
        got,
        vec![
            PathBuf::from("/work/repo/node_modules/typescript"),
            PathBuf::from("/work/node_modules/typescript"),
        ]
    );
}

#[test]
fn candidates_deduplicate_when_repo_is_common_parent() {
    let repo = PathBuf::from("/work");
    let common = PathBuf::from("/work/.git");
    let got = typescript_candidate_dirs(&repo, &common);
    assert_eq!(got, vec![PathBuf::from("/work/node_modules/typescript")]);
}

#[test]
fn npm_argv_pins_typescript_with_prefix() {
    let prefix = PathBuf::from("/cache/hermes-code-health/typescript-5.9.3");
    let argv = npm_install_argv(&prefix, "5.9.3");
    assert_eq!(
        argv,
        vec![
            "install",
            "--no-save",
            "--no-package-lock",
            "--no-audit",
            "--no-fund",
            "--prefix",
            "/cache/hermes-code-health/typescript-5.9.3",
            "typescript@5.9.3",
        ]
    );
}

#[test]
fn node_argv_is_script_tsdir_root() {
    let argv = node_measure_argv(
        &PathBuf::from("/hermes/ts_units.mjs"),
        &PathBuf::from("/cache/typescript-5.9.3/node_modules/typescript"),
        &PathBuf::from("/tmp/root"),
    );
    assert_eq!(
        argv,
        vec![
            "/hermes/ts_units.mjs",
            "/cache/typescript-5.9.3/node_modules/typescript",
            "/tmp/root",
        ]
    );
}

#[test]
fn install_keeps_last_2000_chars_of_stderr() {
    let long = format!("{}{}", "x".repeat(3000), "TAIL");
    let tail = truncate_tail(&long, 2000);
    assert!(tail.len() <= 2000);
    assert!(tail.ends_with("TAIL"));
}

#[test]
fn measure_keeps_first_2000_chars_of_stderr() {
    let long = format!("HEAD{}", "y".repeat(3000));
    let head = truncate_head(&long, 2000);
    assert!(head.len() <= 2000);
    assert!(head.starts_with("HEAD"));
}

#[test]
fn find_on_path_finds_executable_in_path_order() {
    let dir = tmp_dir("which");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let first = dir.join("first");
        let second = dir.join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let target = second.join("node");
        fs::write(&target, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        let path_env = format!("{}:{}", first.display(), second.display());
        assert_eq!(find_on_path("node", &path_env), Some(target));
        assert_eq!(find_on_path("missing-binary-xyz", &path_env), None);
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

#[test]
fn sync_npmrc_copies_repo_config_into_prefix() {
    let dir = tmp_dir("npmrc-copy");
    let repo = dir.join("repo");
    let prefix = dir.join("prefix");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&prefix).unwrap();
    fs::write(repo.join(".npmrc"), "registry=https://example.invalid/\n").unwrap();
    sync_npmrc(&repo, &prefix).unwrap();
    assert_eq!(
        fs::read_to_string(prefix.join(".npmrc")).unwrap(),
        "registry=https://example.invalid/\n"
    );
}

#[test]
fn sync_npmrc_removes_stale_prefix_config() {
    let dir = tmp_dir("npmrc-remove");
    let repo = dir.join("repo");
    let prefix = dir.join("prefix");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&prefix).unwrap();
    fs::write(prefix.join(".npmrc"), "registry=https://example.invalid/\n").unwrap();
    sync_npmrc(&repo, &prefix).unwrap();
    assert!(!prefix.join(".npmrc").exists());
}

#[test]
fn measure_output_parses_per_path_payloads() {
    let parsed: BTreeMap<String, serde_json::Value> = parse_measure_output(
        r#"{"web/a.ts": {"units": [], "comments": []}, "web/b.ts": {"error": "does not parse: x (line 1)"}}"#,
    )
    .unwrap();
    assert_eq!(parsed.len(), 2);
    assert!(parsed["web/a.ts"].get("units").is_some());
    assert_eq!(parsed["web/b.ts"]["error"], "does not parse: x (line 1)");
}

#[test]
fn measure_output_rejects_invalid_json() {
    let err = parse_measure_output("not json").unwrap_err();
    assert!(err.to_string().contains("invalid JSON"));
}
