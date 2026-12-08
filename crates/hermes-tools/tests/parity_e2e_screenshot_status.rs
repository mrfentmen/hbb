//! Parity oracles for `scripts/ci/e2e_screenshot_status.py` @ a6d60ed.
//! Upstream tests: `tests/ci/test_e2e_screenshot_status.py`.

use hermes_tools::e2e_screenshot_status::{
    base_screenshot_names, build_manifest, build_status, is_explicit_screenshot, render_manifest,
    render_status, run, select_evidence,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

fn touch(dir: &Path, name: &str) {
    fs::write(dir.join(name), b"png").expect("fixture png");
}

#[test]
fn status_selects_only_new_explicit_screenshots_and_all_diffs() {
    // tests/ci/test_e2e_screenshot_status.py:17-38.
    let tmp = tempfile::tempdir().expect("tempdir");
    for name in [
        "explicit-proof.png",
        "test-finished-1.png",
        "visual-actual.png",
        "visual-expected.png",
        "visual-diff.png",
    ] {
        touch(tmp.path(), name);
    }
    let base_manifest = tmp.path().join("main-manifest.json");
    fs::write(
        &base_manifest,
        r#"{"screenshot_names":["already-on-main.png"]}"#,
    )
    .expect("base manifest");
    touch(tmp.path(), "already-on-main.png");

    let selection = select_evidence(tmp.path(), Some(&base_manifest));
    assert_eq!(selection.screenshots.len(), 1);
    assert_eq!(
        selection.screenshots[0].file_name().and_then(|n| n.to_str()),
        Some("explicit-proof.png")
    );
    assert_eq!(selection.diffs.len(), 1);
    assert_eq!(
        selection.diffs[0].diff.file_name().and_then(|n| n.to_str()),
        Some("visual-diff.png")
    );
    assert_eq!(
        selection.diffs[0]
            .actual
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str()),
        Some("visual-actual.png")
    );
    assert_eq!(
        selection.diffs[0]
            .expected
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str()),
        Some("visual-expected.png")
    );

    let status = build_status(&selection, "https://github.test/artifacts/1");
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].source, "playwright e2e");
    let result = &status[0].results[0];
    assert_eq!(result.kind, "info");
    assert_eq!(result.title, "Desktop E2E visual evidence");
    assert_eq!(result.summary, "1 new screenshot vs main; 1 visual diff.");
    assert_eq!(
        result.link.as_deref(),
        Some("https://github.test/artifacts/1")
    );
    assert_eq!(result.link_label.as_deref(), Some("View test artifacts"));
}

#[test]
fn cli_outputs_end_with_newline_and_empty_status_when_no_evidence() {
    // tests/ci/test_e2e_screenshot_status.py:41-53: empty results dir, no
    // base manifest -> empty selection, `"[]\n"` status and an empty manifest.
    let tmp = tempfile::tempdir().expect("tempdir");
    let manifest = tmp.path().join("main-manifest.json");
    let output = tmp.path().join("review-status.json");

    run(tmp.path(), None, &manifest, "", &output).expect("run writes files");

    assert_eq!(
        fs::read_to_string(&output).expect("status"),
        "[]\n"
    );
    assert_eq!(
        fs::read_to_string(&manifest).expect("manifest"),
        "{\"screenshot_names\": [], \"version\": 1}\n"
    );
}

#[test]
fn automatic_and_comparator_outputs_are_not_explicit() {
    assert!(is_explicit_screenshot("explicit-proof.png"));
    assert!(!is_explicit_screenshot("test-finished-1.png"));
    assert!(!is_explicit_screenshot("test-failed-2.png"));
    assert!(!is_explicit_screenshot("visual-actual.png"));
    assert!(!is_explicit_screenshot("visual-expected.png"));
    assert!(!is_explicit_screenshot("visual-diff.png"));
    // Prefix match is anchored: "my-test-finished-x.png" is explicit upstream.
    assert!(is_explicit_screenshot("my-test-finished-x.png"));
}

#[test]
fn manifest_dedups_and_sorts_names() {
    let tmp = tempfile::tempdir().expect("tempdir");
    fs::create_dir(tmp.path().join("sub")).expect("subdir");
    touch(tmp.path(), "b-shot.png");
    touch(tmp.path(), "a-shot.png");
    touch(&tmp.path().join("sub"), "a-shot.png");
    touch(tmp.path(), "test-failed-9.png");

    let manifest = build_manifest(tmp.path());
    assert_eq!(manifest.version, 1);
    assert_eq!(
        manifest.screenshot_names,
        vec!["a-shot.png".to_string(), "b-shot.png".to_string()]
    );
    assert_eq!(
        render_manifest(&manifest),
        "{\"screenshot_names\": [\"a-shot.png\", \"b-shot.png\"], \"version\": 1}\n"
    );
}

#[test]
fn missing_root_yields_empty_manifest_and_selection() {
    let missing = Path::new("/definitely/not/here/e2e-results");
    assert_eq!(
        render_manifest(&build_manifest(missing)),
        "{\"screenshot_names\": [], \"version\": 1}\n"
    );
    let selection = select_evidence(missing, None);
    assert!(selection.screenshots.is_empty());
    assert!(selection.diffs.is_empty());
    assert!(build_status(&selection, "").is_empty());
    assert_eq!(render_status(&[]), "[]\n");
}

#[test]
fn base_manifest_unavailable_means_no_screenshots_but_keeps_diffs() {
    // `_base_screenshot_names` returns None: never guess newness, yet diffs
    // are still collected.
    assert_eq!(base_screenshot_names(None), None);
    assert_eq!(
        base_screenshot_names(Some(Path::new("/definitely/not/here.json"))),
        None
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    touch(tmp.path(), "fresh.png");
    touch(tmp.path(), "visual-diff.png");
    let selection = select_evidence(tmp.path(), None);
    assert!(selection.screenshots.is_empty());
    assert_eq!(selection.diffs.len(), 1);
    // Diffs alone still produce a status entry.
    let status = build_status(&selection, "");
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].results[0].summary, "1 visual diff.");
    assert!(status[0].results[0].link.is_none());
}

#[test]
fn malformed_base_manifests_are_unavailable() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let bad_json = tmp.path().join("bad.json");
    fs::write(&bad_json, "{not json").expect("write");
    assert_eq!(base_screenshot_names(Some(&bad_json)), None);

    let not_dict = tmp.path().join("list.json");
    fs::write(&not_dict, "[\"a.png\"]").expect("write");
    assert_eq!(base_screenshot_names(Some(&not_dict)), None);

    let bad_names = tmp.path().join("bad-names.json");
    fs::write(&bad_names, r#"{"screenshot_names": "a.png"}"#).expect("write");
    assert_eq!(base_screenshot_names(Some(&bad_names)), None);

    // Missing key defaults to an empty set; non-strings are skipped.
    let no_key = tmp.path().join("no-key.json");
    fs::write(&no_key, "{}").expect("write");
    assert_eq!(
        base_screenshot_names(Some(&no_key)),
        Some(BTreeSet::new())
    );
    let mixed = tmp.path().join("mixed.json");
    fs::write(&mixed, r#"{"screenshot_names": ["a.png", 7, null]}"#).expect("write");
    assert_eq!(
        base_screenshot_names(Some(&mixed)),
        Some(BTreeSet::from(["a.png".to_string()]))
    );
    // UTF-8 BOM is accepted like upstream `encoding="utf-8-sig"`.
    let bom = tmp.path().join("bom.json");
    fs::write(&bom, "\u{FEFF}{\"screenshot_names\": [\"b.png\"]}").expect("write");
    assert_eq!(
        base_screenshot_names(Some(&bom)),
        Some(BTreeSet::from(["b.png".to_string()]))
    );
}

#[test]
fn plural_and_link_forms_match_upstream() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let base = tmp.path().join("base.json");
    fs::write(&base, r#"{"screenshot_names": []}"#).expect("write");
    touch(tmp.path(), "one.png");
    touch(tmp.path(), "two.png");
    touch(tmp.path(), "v1-diff.png");
    touch(tmp.path(), "v1-actual.png");
    touch(tmp.path(), "v2-diff.png");

    let selection = select_evidence(tmp.path(), Some(&base));
    assert_eq!(selection.screenshots.len(), 2);
    assert_eq!(selection.diffs.len(), 2);
    // v1 keeps its actual sibling; v2 has neither sibling.
    assert!(selection.diffs[0].actual.is_some());
    assert!(selection.diffs[0].expected.is_none());
    assert!(selection.diffs[1].actual.is_none());
    assert!(selection.diffs[1].expected.is_none());

    let with_link = build_status(&selection, "https://x.test/a");
    assert_eq!(
        with_link[0].results[0].summary,
        "2 new screenshots vs main; 2 visual diffs."
    );
    let rendered = render_status(&with_link);
    assert!(rendered.ends_with('\n'));
    let parsed: serde_json::Value = serde_json::from_str(&rendered).expect("valid json");
    assert_eq!(parsed[0]["source"], "playwright e2e");
    assert_eq!(parsed[0]["results"][0]["kind"], "info");
    assert_eq!(
        parsed[0]["results"][0]["link_label"],
        "View test artifacts"
    );

    let no_link = build_status(&selection, "");
    assert!(no_link[0].results[0].link.is_none());
    let rendered_no_link = render_status(&no_link);
    let parsed_no_link: serde_json::Value =
        serde_json::from_str(&rendered_no_link).expect("valid json");
    assert!(parsed_no_link[0]["results"][0].get("link").is_none());
    assert!(parsed_no_link[0]["results"][0]
        .get("link_label")
        .is_none());
}
