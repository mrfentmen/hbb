//! Parity oracles for `scripts/ci/lockfile_diff.py` @ `a6d60ed` (plus the
//! `section` / `section_keys` reader it imports from `scripts/ci/pnpm_lock.py`).
//!
//! Oracle: source-as-oracle (no dedicated upstream test file — the contract
//! is the module docstring plus each function's behavior). Every assertion
//! below traces to an upstream line: npm reduction skips the root and
//! versionless entries, `split_key` splits past a scope `@`, `bare` drops
//! peer suffixes, `diff_locks` returns path-sorted added/removed/updated,
//! `display_name` nests deduped paths, `render_markdown` emits per-lockfile
//! `####` fragments (empty when nothing changed), pnpm parsing joins
//! multi-version rows / skips `link:` / collapses peer snapshot variants,
//! and hidden moves surface only when every named version stays locked on
//! both sides.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use hermes_tools::lockfile_diff::{
    bare, diff_locks, diff_npm_locks, diff_pnpm_locks, diff_refs, display_name,
    is_supported_lockfile, parse_lockfile, parse_pnpm_lockfile, render_markdown, section_keys,
    split_key, tracked_lockfiles, LockfileError,
};

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn pnpm_lock(packages: &str, importers: &str, snapshots: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\n\nimporters:\n\n{importers}\npackages:\n\n{packages}\nsnapshots:\n\n{snapshots}\n"
    )
}

const BASE_PACKAGES: &str = "  react@18.2.0:\n    resolution: {integrity: sha512-a}\n  left-pad@1.3.0:\n    resolution: {integrity: sha512-b}\n";
const BASE_IMPORTERS: &str = "  .:\n    dependencies:\n      react:\n        specifier: ^18.2.0\n        version: 18.2.0\n";
const BASE_SNAPSHOTS: &str = "  react@18.2.0:\n    dependencies:\n      loose-envify: 1.4.0\n";

fn base_pnpm() -> String {
    pnpm_lock(BASE_PACKAGES, BASE_IMPORTERS, BASE_SNAPSHOTS)
}

// --- npm reduction -----------------------------------------------------------

#[test]
fn npm_parse_skips_root_and_versionless_entries() {
    let text = serde_json::json!({
        "packages": {
            "": {"version": "9.9.9"},
            "node_modules/react": {"version": "18.2.0"},
            "node_modules/linked": {},
            "node_modules/empty": {"version": ""},
            "node_modules/nested/node_modules/react": {"version": "17.0.2"},
        }
    })
    .to_string();
    let got = parse_lockfile(&text).expect("parse");
    assert_eq!(got.len(), 2);
    assert_eq!(got.get("node_modules/react").map(String::as_str), Some("18.2.0"));
    assert_eq!(
        got.get("node_modules/nested/node_modules/react").map(String::as_str),
        Some("17.0.2")
    );
}

#[test]
fn npm_parse_invalid_json_errors() {
    assert!(matches!(
        parse_lockfile("not json"),
        Err(LockfileError::Json(_))
    ));
}

#[test]
fn split_key_handles_scopes_and_plain_names() {
    assert_eq!(
        split_key("@scope/name@1.2.3(peer@4)").expect("scoped"),
        ("@scope/name".to_string(), "1.2.3(peer@4)".to_string())
    );
    assert_eq!(
        split_key("left-pad@1.3.0").expect("plain"),
        ("left-pad".to_string(), "1.3.0".to_string())
    );
    assert!(split_key("noversion").is_err());
}

#[test]
fn bare_drops_peer_suffix() {
    assert_eq!(bare("0.33.0(react@19.3.0)"), "0.33.0");
    assert_eq!(bare("18.2.0"), "18.2.0");
}

// --- diff_locks --------------------------------------------------------------

#[test]
fn diff_locks_sorts_added_removed_updated_by_path() {
    let base = map(&[("b", "1"), ("a", "1"), ("same", "1"), ("chg", "1")]);
    let head = map(&[("b", "1"), ("c", "2"), ("same", "1"), ("chg", "2"), ("a", "1")]);
    let diff = diff_locks(&base, &head);
    assert_eq!(diff.added, vec![("c".to_string(), "2".to_string())]);
    assert_eq!(diff.removed, Vec::<(String, String)>::new());
    // `a` unchanged, so only `chg` is updated.
    assert_eq!(
        diff.updated,
        vec![("chg".to_string(), "1".to_string(), "2".to_string())]
    );

    let base2 = map(&[("z", "1"), ("a", "9")]);
    let head2 = map(&[("m", "1")]);
    let diff2 = diff_locks(&base2, &head2);
    assert_eq!(
        diff2.removed,
        vec![
            ("a".to_string(), "9".to_string()),
            ("z".to_string(), "1".to_string())
        ]
    );
}

// --- display_name ------------------------------------------------------------

#[test]
fn display_name_top_level_and_nested() {
    assert_eq!(display_name("node_modules/react"), "react");
    assert_eq!(
        display_name("node_modules/foo/node_modules/@scope/bar"),
        "@scope/bar *(nested under foo)*"
    );
    assert_eq!(
        display_name("node_modules/a/node_modules/b/node_modules/c"),
        "c *(nested under a → b)*"
    );
}

// --- render_markdown ---------------------------------------------------------

#[test]
fn render_markdown_orders_updated_added_removed_and_skips_empty() {
    let mut diffs = BTreeMap::new();
    diffs.insert("pkg/package-lock.json".to_string(), diff_locks(&map(&[("node_modules/a", "1")]), &map(&[("node_modules/a", "2"), ("node_modules/b", "3")])));
    diffs.insert("other/package-lock.json".to_string(), diff_locks(&map(&[]), &map(&[])));
    let md = render_markdown(&diffs);
    assert!(md.contains("#### `pkg/package-lock.json`"));
    assert!(!md.contains("other/package-lock.json"));
    let updated = md.find("| a | `1` | `2` |").expect("updated row");
    let added = md.find("| ➕ b | — | `3` |").expect("added row");
    assert!(updated < added);
    assert!(md.ends_with('\n'));
}

#[test]
fn render_markdown_empty_when_nothing_changed() {
    let mut diffs = BTreeMap::new();
    diffs.insert("p/package-lock.json".to_string(), diff_locks(&map(&[("a", "1")]), &map(&[("a", "1")])));
    assert_eq!(render_markdown(&diffs), "");
    assert_eq!(render_markdown(&BTreeMap::new()), "");
}

#[test]
fn render_markdown_removed_row_shape() {
    let mut diffs = BTreeMap::new();
    diffs.insert(
        "package-lock.json".to_string(),
        diff_locks(&map(&[("node_modules/gone", "4")]), &map(&[])),
    );
    let md = render_markdown(&diffs);
    assert!(md.contains("| ➖ gone | `4` | — |"));
}

// --- pnpm reader -------------------------------------------------------------

#[test]
fn pnpm_package_versions_join_multiple_locks() {
    let text = pnpm_lock(
        "  react@18.2.0:\n    resolution: {integrity: a}\n  react@17.0.2:\n    resolution: {integrity: b}\n",
        BASE_IMPORTERS,
        BASE_SNAPSHOTS,
    );
    let got = parse_pnpm_lockfile(&text).expect("parse");
    assert_eq!(got.get("react").map(String::as_str), Some("17.0.2, 18.2.0"));
}

#[test]
fn pnpm_rejects_wrong_lockfile_version() {
    let text = "lockfileVersion: '6.0'\n\npackages:\n\n  a@1.0.0:\n    resolution: {}\n";
    let err = parse_pnpm_lockfile(text).expect_err("version");
    assert!(err.to_string().contains("unsupported"), "{err}");
}

#[test]
fn pnpm_rejects_multiple_documents() {
    let text = "lockfileVersion: '9.0'\n---\nlockfileVersion: '9.0'\n";
    let err = parse_pnpm_lockfile(text).expect_err("docs");
    assert!(err.to_string().contains("one YAML document"), "{err}");
}

#[test]
fn pnpm_section_keys_reads_only_keys() {
    let keys = section_keys(&base_pnpm(), "packages").expect("keys");
    assert_eq!(keys, vec!["react@18.2.0".to_string(), "left-pad@1.3.0".to_string()]);
}

#[test]
fn pnpm_unreadable_line_errors() {
    let text = "lockfileVersion: '9.0'\n\npackages:\n\tbad-tab: 1\n";
    let err = section_keys(text, "packages").expect_err("tab");
    assert!(err.to_string().contains("unreadable packages line"), "{err}");
}

// --- pnpm diff: hidden moves -------------------------------------------------

#[test]
fn pnpm_project_move_surfaces_only_when_versions_stay_locked() {
    // Both sides lock semver 7.8.5 and 7.7.4; the project moves between them.
    let packages = "  semver@7.7.4:\n    resolution: {integrity: a}\n  semver@7.8.5:\n    resolution: {integrity: b}\n";
    let base_importers = "  .:\n    dependencies:\n      semver:\n        specifier: ^7.0.0\n        version: 7.8.5\n";
    let head_importers = "  .:\n    dependencies:\n      semver:\n        specifier: ^7.0.0\n        version: 7.7.4\n";
    let base = pnpm_lock(packages, base_importers, "");
    let head = pnpm_lock(packages, head_importers, "");
    let diff = diff_pnpm_locks(&base, &head).expect("diff");
    // Package rows cannot show it (both versions stay locked); the move surfaces.
    assert!(
        !diff.updated.iter().any(|(p, _, _)| p == "semver"),
        "package rows hide it: {diff:?}"
    );
    // The move surfaces as one `*(root)*` row.
    let all_rows: Vec<String> = diff
        .added
        .iter()
        .map(|(p, _)| p.clone())
        .chain(diff.removed.iter().map(|(p, _)| p.clone()))
        .chain(diff.updated.iter().map(|(p, _, _)| p.clone()))
        .collect();
    assert!(
        all_rows.iter().any(|p| p == "semver *(root)*"),
        "hidden project move missing: {all_rows:?}"
    );
}

#[test]
fn pnpm_project_move_hidden_when_version_bump_explains_it() {
    // Head bumps semver 7.8.5 -> 7.9.0; the package row already explains it.
    let base = pnpm_lock(
        "  semver@7.8.5:\n    resolution: {integrity: a}\n",
        "  .:\n    dependencies:\n      semver:\n        specifier: ^7.0.0\n        version: 7.8.5\n",
        "",
    );
    let head = pnpm_lock(
        "  semver@7.9.0:\n    resolution: {integrity: b}\n",
        "  .:\n    dependencies:\n      semver:\n        specifier: ^7.0.0\n        version: 7.9.0\n",
        "",
    );
    let diff = diff_pnpm_locks(&base, &head).expect("diff");
    assert!(diff.updated.iter().any(|(p, _, _)| p == "semver"));
    assert!(
        !diff.updated.iter().any(|(p, _, _)| p == "semver *(root)*"),
        "bump must not repeat per dependent: {diff:?}"
    );
}

#[test]
fn pnpm_snapshot_move_surfaces_via_consumer() {
    let packages = "  loose-envify@1.4.0:\n    resolution: {integrity: a}\n  loose-envify@1.3.1:\n    resolution: {integrity: b}\n  react@18.2.0:\n    resolution: {integrity: c}\n";
    let base_snap = "  react@18.2.0:\n    dependencies:\n      loose-envify: 1.4.0\n";
    let head_snap = "  react@18.2.0:\n    dependencies:\n      loose-envify: 1.3.1\n";
    let base = pnpm_lock(packages, BASE_IMPORTERS, base_snap);
    let head = pnpm_lock(packages, BASE_IMPORTERS, head_snap);
    let diff = diff_pnpm_locks(&base, &head).expect("diff");
    let rows: Vec<String> = diff
        .updated
        .iter()
        .map(|(p, _, _)| p.clone())
        .collect();
    assert!(
        rows.iter().any(|p| p == "loose-envify *(via react@18.2.0)*"),
        "snapshot move missing: {rows:?}"
    );
}

#[test]
fn pnpm_project_add_remove_is_one_row_with_count() {
    let base = pnpm_lock(BASE_PACKAGES, BASE_IMPORTERS, BASE_SNAPSHOTS);
    let head_importers = "  .:\n    dependencies:\n      react:\n        specifier: ^18.2.0\n        version: 18.2.0\n  web:\n    dependencies:\n      left-pad:\n        specifier: ^1.0.0\n        version: 1.3.0\n";
    let head = pnpm_lock(BASE_PACKAGES, head_importers, BASE_SNAPSHOTS);
    let diff = diff_pnpm_locks(&base, &head).expect("diff");
    assert!(
        diff.added.iter().any(|(p, v)| p == "project web" && v == "1 locked dependency"),
        "{diff:?}"
    );
    let back = diff_pnpm_locks(&head, &base).expect("reverse");
    assert!(
        back.removed.iter().any(|(p, v)| p == "project web" && v == "1 locked dependency"),
        "{back:?}"
    );
}

#[test]
fn pnpm_link_deps_are_ignored() {
    let importers = "  .:\n    dependencies:\n      local:\n        specifier: link:../local\n        version: link:../local\n      react:\n        specifier: ^18.2.0\n        version: 18.2.0\n";
    let text = pnpm_lock(BASE_PACKAGES, importers, BASE_SNAPSHOTS);
    // Parses (link skipped) and diffing an empty project set against itself is quiet.
    let diff = diff_pnpm_locks(&text, &text).expect("diff");
    assert!(diff.is_empty());
}

#[test]
fn pnpm_empty_text_means_missing_side() {
    let diff = diff_pnpm_locks("", &base_pnpm()).expect("diff");
    assert!(!diff.added.is_empty());
    let back = diff_pnpm_locks(&base_pnpm(), "").expect("reverse");
    assert!(!back.removed.is_empty());
}

// --- npm diff + supported names ----------------------------------------------

#[test]
fn npm_diff_round_trip_and_supported_names() {
    assert!(is_supported_lockfile("package-lock.json"));
    assert!(is_supported_lockfile("nested/dir/pnpm-lock.yaml"));
    assert!(!is_supported_lockfile("Cargo.lock"));
    let base = serde_json::json!({"packages": {"node_modules/a": {"version": "1"}}}).to_string();
    let head = serde_json::json!({"packages": {"node_modules/a": {"version": "2"}}}).to_string();
    let diff = diff_npm_locks(&base, &head).expect("diff");
    assert_eq!(
        diff.updated,
        vec![("node_modules/a".to_string(), "1".to_string(), "2".to_string())]
    );
    let empty = diff_npm_locks("", "").expect("empty");
    assert!(empty.is_empty());
}

// --- git-backed diff_refs -----------------------------------------------------

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

#[test]
fn diff_refs_same_ref_is_quiet_and_finds_lockfile() {
    let tmp = tempfile::tempdir().expect("temp");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).expect("mkdir");
    git(&repo, &["init", "-q"]);
    let lock = serde_json::json!({"packages": {"node_modules/a": {"version": "1"}}}).to_string();
    fs::write(repo.join("package-lock.json"), lock).expect("write");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let tracked = tracked_lockfiles("HEAD", &repo).expect("tracked");
    assert!(tracked.contains("package-lock.json"), "{tracked:?}");
    let diffs = diff_refs("HEAD", "HEAD", &repo).expect("diff");
    assert_eq!(diffs.len(), 1);
    assert!(diffs["package-lock.json"].is_empty());
}
