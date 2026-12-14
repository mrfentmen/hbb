//! Parity oracles for `scripts/releases/authors.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/scripts/test_contributor_map.py` (loader,
//! merge-wins, case-insensitive resolve) plus the `resolve_author` call sites
//! in `scripts/release.py` and `scripts/contributor_audit.py`.

use std::collections::BTreeMap;
use std::fs;

use hermes_tools::releases_authors::{
    load_contributor_dir, mapped_login, merge_author_maps, resolve_author,
};

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

#[test]
fn loader_reads_login_from_first_noncomment_line() {
    // test_contributor_map.py: comment then login then trailing note.
    let dir = tempfile::TempDir::new().unwrap();
    fs::write(
        dir.path().join("jane@example.com"),
        "# salvage PR #1\njanedoe\n# trailing note\n",
    )
    .unwrap();
    assert_eq!(
        load_contributor_dir(dir.path()),
        map(&[("jane@example.com", "janedoe")])
    );
}

#[test]
fn loader_strips_at_prefix_bom_and_skips_dotfiles_dirs_and_unreadable() {
    let dir = tempfile::TempDir::new().unwrap();
    fs::write(dir.path().join("a@example.com"), "@alice\n").unwrap();
    fs::write(dir.path().join("b@example.com"), "\u{feff}bob\n").unwrap();
    fs::write(dir.path().join("c@example.com"), "   \n# only comments\n").unwrap();
    fs::write(dir.path().join(".hidden@example.com"), "hidden\n").unwrap();
    fs::create_dir(dir.path().join("folder@example.com")).unwrap();
    let mapping = load_contributor_dir(dir.path());
    assert_eq!(
        mapping,
        map(&[("a@example.com", "alice"), ("b@example.com", "bob")])
    );
}

#[test]
fn loader_missing_dir_yields_empty_map() {
    let dir = tempfile::TempDir::new().unwrap();
    assert!(load_contributor_dir(&dir.path().join("no-such-dir")).is_empty());
}

#[test]
fn effective_map_merges_legacy_and_directory_with_directory_winning() {
    // authors.py: `{**LEGACY_AUTHOR_MAP, **_load_contributor_dir()}`.
    let legacy = map(&[("old@example.com", "oldlogin"), ("dup@example.com", "legacy")]);
    let extra = map(&[("dup@example.com", "dir"), ("new@example.com", "newlogin")]);
    let merged = merge_author_maps(&legacy, &extra);
    assert_eq!(merged.get("old@example.com").map(String::as_str), Some("oldlogin"));
    assert_eq!(merged.get("dup@example.com").map(String::as_str), Some("dir"));
    assert_eq!(merged.get("new@example.com").map(String::as_str), Some("newlogin"));
}

#[test]
fn every_mapping_resolves_whatever_case_the_commit_uses() {
    // test_contributor_map.py: upper/lower/swapcase of each key still resolves.
    let author_map = map(&[("Jane.Doe@Example.com", "janedoe")]);
    for variant in ["JANE.DOE@EXAMPLE.COM", "jane.doe@example.com", "jANE.dOE@eXAMPLE.COM"] {
        assert_eq!(resolve_author(&author_map, "someone", variant), "@janedoe");
        assert_eq!(mapped_login(&author_map, variant), Some("janedoe"));
    }
}

#[test]
fn resolve_author_prefers_mapped_login_over_noreply() {
    let author_map = map(&[("123+boss@users.noreply.github.com", "realboss")]);
    assert_eq!(
        resolve_author(&author_map, "Someone", "123+boss@users.noreply.github.com"),
        "@realboss"
    );
}

#[test]
fn resolve_author_handles_id_plus_login_noreply() {
    let author_map = BTreeMap::new();
    assert_eq!(
        resolve_author(&author_map, "Name", "122438640+ragingbulld@users.noreply.github.com"),
        "@ragingbulld"
    );
}

#[test]
fn resolve_author_handles_bare_noreply_and_keeps_plus_without_id() {
    let author_map = BTreeMap::new();
    assert_eq!(
        resolve_author(&author_map, "Name", "hydraxman@users.noreply.github.com"),
        "@hydraxman"
    );
    // No leading digits: second upstream pattern keeps the whole local part.
    assert_eq!(
        resolve_author(&author_map, "Name", "abc+foo@users.noreply.github.com"),
        "@abc+foo"
    );
}

#[test]
fn resolve_author_falls_back_to_git_name() {
    let author_map = BTreeMap::new();
    assert_eq!(
        resolve_author(&author_map, "Jane Doe", "jane@unknown.example"),
        "Jane Doe"
    );
    assert_eq!(
        resolve_author(&author_map, "Jane Doe", "@users.noreply.github.com"),
        "Jane Doe"
    );
}
