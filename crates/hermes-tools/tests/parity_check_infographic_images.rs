//! Parity oracles for `scripts/ci/check_infographic_images.py` @ a6d60ed.
//! Observable contract is `tests/ci/test_repo_guard_checks.py:84-96`
//! (`test_infographic_images_fail_in_any_spelling_and_other_images_pass`).

use hermes_tools::check_infographic_images::{
    action_required_status, clean_status, exit_code, failure_report,
    filter_tracked_infographic_images, is_infographic_path, is_raster_image,
    is_tracked_infographic_image, offenders_from_ls_files_z, EXPLANATION, EXIT_CLEAN,
    EXIT_OFFENDERS, HOW_TO_FIX, NOTICE_LINE, STATUS_SOURCE, STATUS_SUMMARY, STATUS_TITLE,
};

#[test]
fn product_imagery_and_notes_pass() {
    // Upstream: {"docs/assets/infographic.png": ..., "infographic/notes.md": ...} -> 0.
    let offenders = filter_tracked_infographic_images(
        ["docs/assets/infographic.png", "infographic/notes.md"]
            .iter()
            .copied(),
    );
    assert!(offenders.is_empty());
    assert_eq!(exit_code(&offenders), EXIT_CLEAN);
    assert_eq!(exit_code(&offenders), 0);
}

#[test]
fn any_spelling_at_any_depth_fails() {
    // Upstream: {"pr/infograficos/a.PNG": ..., "x/Infographic-v2/b.jpeg": ...} -> 1.
    let offenders = filter_tracked_infographic_images(
        ["pr/infograficos/a.PNG", "x/Infographic-v2/b.jpeg"]
            .iter()
            .copied(),
    );
    assert_eq!(
        offenders,
        vec![
            "pr/infograficos/a.PNG".to_string(),
            "x/Infographic-v2/b.jpeg".to_string(),
        ]
    );
    assert_eq!(exit_code(&offenders), EXIT_OFFENDERS);
    assert_eq!(exit_code(&offenders), 1);
    let report = failure_report(&offenders);
    assert!(report.contains("::error::2 PR-infographic image(s) are tracked in git."));
    assert!(report.contains("  pr/infograficos/a.PNG\n"));
    assert!(report.contains("  x/Infographic-v2/b.jpeg\n"));
}

#[test]
fn failure_report_matches_upstream_print_sequence() {
    let offenders = vec!["pr/infograficos/a.PNG".to_string()];
    let expected = format!(
        "\n::error::1 PR-infographic image(s) are tracked in git.\n\n  pr/infograficos/a.PNG\n\n{EXPLANATION}\n"
    );
    assert_eq!(failure_report(&offenders), expected);
}

#[test]
fn review_status_payload_matches_action_required_call() {
    // Upstream publishes action_required("committed infographics",
    // "PR infographic committed to the repo",
    // "Infographic images belong in the PR description, never in git.",
    // HOW_TO_FIX, "") and [] on the clean path.
    assert_eq!(clean_status(), serde_json::Value::Array(Vec::new()));
    let status = action_required_status();
    let results = status.as_array().expect("status is a list");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["source"], serde_json::json!(STATUS_SOURCE));
    assert_eq!(results[0]["source"], serde_json::json!("committed infographics"));
    let result = &results[0]["results"][0];
    assert_eq!(result["kind"], serde_json::json!("action_required"));
    assert_eq!(result["title"], serde_json::json!(STATUS_TITLE));
    assert_eq!(
        result["title"],
        serde_json::json!("PR infographic committed to the repo")
    );
    assert_eq!(result["summary"], serde_json::json!(STATUS_SUMMARY));
    assert_eq!(result["detail"], serde_json::json!(""));
    assert_eq!(result["how_to_fix"], serde_json::json!(HOW_TO_FIX));
}

#[test]
fn segment_match_is_directory_scoped_not_name_scoped() {
    assert!(is_infographic_path("infographic/a.png"));
    assert!(is_infographic_path("pr/infograficos/a.PNG"));
    assert!(is_infographic_path("x/Infographic-v2/b.jpeg"));
    assert!(is_infographic_path("INFOGRAPHIC/a.png"));
    assert!(is_infographic_path("a/infografx/b.gif"));
    // Bare files never match: the segment pattern requires a trailing slash.
    assert!(!is_infographic_path("infographic.png"));
    assert!(!is_infographic_path("a/infographic.png"));
    assert!(!is_infographic_path("docs/assets/logo.png"));
    // Mid-segment occurrences never match: (^|/) anchors the spelling.
    assert!(!is_infographic_path("myinfographic/a.png"));
    assert!(!is_infographic_path("a/myinfographic/b.png"));
    assert!(!is_infographic_path("README.md"));
}

#[test]
fn raster_match_covers_upstream_extensions_case_insensitively() {
    for raster in [
        "a.png",
        "a.PNG",
        "a.jpg",
        "a.JPG",
        "a.jpeg",
        "a.JPEG",
        "a.webp",
        "a.WEBP",
        "a.gif",
        "a.GIF",
    ] {
        assert!(is_raster_image(raster), "{raster}");
    }
    for other in ["a.svg", "a.md", "a.txt", "a.png.txt", "a.png/"] {
        assert!(!is_raster_image(other), "{other}");
    }
}

#[test]
fn combined_predicate_keeps_only_both() {
    assert!(is_tracked_infographic_image("infographic/a.png"));
    assert!(!is_tracked_infographic_image("infographic/notes.md"));
    assert!(!is_tracked_infographic_image("docs/assets/infographic.png"));
}

#[test]
fn nul_split_filters_like_upstream_comprehension() {
    let mut listing = Vec::new();
    listing.extend_from_slice(b"infographic/notes.md\0");
    listing.extend_from_slice(b"pr/infograficos/a.PNG\0");
    listing.extend_from_slice(b"docs/assets/infographic.png\0");
    assert_eq!(
        offenders_from_ls_files_z(&listing),
        vec!["pr/infograficos/a.PNG".to_string()]
    );
    assert!(offenders_from_ls_files_z(b"").is_empty());
}

#[test]
fn constants_carry_upstream_wording() {
    assert_eq!(NOTICE_LINE, "::notice::No committed PR-infographic images.");
    assert!(HOW_TO_FIX.contains("git rm --cached <path-to-image>"));
    assert!(HOW_TO_FIX.contains("![slug](https://<provider-url>)"));
    assert!(EXPLANATION.contains("#48261"));
    assert!(EXPLANATION.contains("#54564"));
    assert!(EXPLANATION.contains("#70552"));
    assert!(EXPLANATION.contains("git rm --cached <path>"));
}
