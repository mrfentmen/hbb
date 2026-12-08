//! Parity oracles for `scripts/ci/catalog_test_files.py` @ a6d60ed (35 LOC).
//! Upstream has one lane test (`tests/ci/test_classify_changes.py:815-831`):
//! the four shipped catalog readers are discovered, nothing under
//! `tests/e2e/` is listed, and `catalog-tests.yml` runs the script into
//! `scripts/run_tests.sh`. These tests mirror that contract branch by
//! branch: per-alternative matching, `test_*.py` gating, `e2e` exclusion,
//! sorted posix output, and BOM-tolerant reads.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_scripts_ci_catalog_test_files

use hermes_tools::scripts_ci_catalog_test_files::{
    catalog_test_files, decode_test_source, is_catalog_test_content, is_excluded,
};
use std::path::Path;

fn write(repo: &Path, rel: &str, bytes: &[u8]) {
    let path = repo.join(rel);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, bytes).expect("write");
}

fn fixture_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path();
    write(repo, "tests/hermes_cli/test_plugin_catalog.py", b"load_catalog(repo)");
    write(repo, "tests/scripts/test_validate_plugin_catalog.py", b"plugin-catalog entry");
    write(repo, "tests/scripts/test_contributor_map.py", b"contributors['x'] emails map");
    write(repo, "tests/website/test_extract_plugins.py", b"extract-plugins list");
    write(repo, "tests/e2e/test_catalog_e2e.py", b"load_catalog(repo)");
    write(repo, "tests/hermes_cli/test_unrelated.py", b"plain unit test");
    write(repo, "tests/hermes_cli/helper_catalog.py", b"plugin-catalog but not a test file");
    dir
}

#[test]
fn discovers_shipped_catalog_readers_sorted_and_skips_e2e() {
    let dir = fixture_repo();
    let files = catalog_test_files(dir.path());
    assert_eq!(
        files,
        vec![
            "tests/hermes_cli/test_plugin_catalog.py".to_string(),
            "tests/scripts/test_contributor_map.py".to_string(),
            "tests/scripts/test_validate_plugin_catalog.py".to_string(),
            "tests/website/test_extract_plugins.py".to_string(),
        ]
    );
    assert!(!files.iter().any(|f| f.starts_with("tests/e2e/")));
}

#[test]
fn every_pattern_alternative_matches() {
    for text in [
        "plugin-catalog",
        "plugin_catalog",
        "load_catalog",
        "get_catalog_dir",
        "contributors/emails",
        "contributors \"emails\"",
        "shared_metrics_catalog",
        "extract-plugins",
        "fetch-plugin-stars",
    ] {
        assert!(is_catalog_test_content(text), "missed {text}");
    }
    assert!(is_catalog_test_content("contributors, emails"));
    assert!(!is_catalog_test_content("plain unit test"));
    assert!(!is_catalog_test_content("contributors emails"));
}

#[test]
fn non_test_filenames_never_listed_even_with_pattern() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "tests/hermes_cli/helper_catalog.py", b"plugin-catalog");
    assert!(catalog_test_files(dir.path()).is_empty());
}

#[test]
fn bom_prefixed_source_still_matches() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(b"plugin-catalog");
    assert_eq!(decode_test_source(&bytes), "plugin-catalog");
    assert!(is_catalog_test_content(&decode_test_source(&bytes)));
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "tests/a/test_bom.py", &bytes);
    assert_eq!(catalog_test_files(dir.path()), vec!["tests/a/test_bom.py".to_string()]);
}

#[test]
fn excluded_prefix_and_missing_tree() {
    assert!(is_excluded("tests/e2e/test_x.py"));
    assert!(!is_excluded("tests/e2e2/test_x.py"));
    assert!(!is_excluded("tests/hermes_cli/test_x.py"));
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(catalog_test_files(&dir.path().join("absent")).is_empty());
}
