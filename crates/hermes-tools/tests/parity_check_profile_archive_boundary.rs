//! Parity oracles for `scripts/ci/check_profile_archive_boundary.py` @ a6d60ed.
//! Mirrors `tests/scripts/test_check_profile_archive_boundary.py`: a clean
//! root passes, archives fail by path without printing contents, and nested
//! archives are rejected.

use std::fs;

use hermes_tools::check_profile_archive_boundary::{
    FORBIDDEN_HEADER, NO_ARCHIVES_MESSAGE, REMEDIATION_MESSAGE, find_forbidden_profile_archives,
    is_profile_archive_name, report_for_offenders,
};

#[test]
fn clean_root_passes_with_no_archives_message() {
    let dir = tempfile::tempdir().expect("tempdir");
    let offenders = find_forbidden_profile_archives(dir.path()).expect("walk");
    assert!(offenders.is_empty());
    assert!(report_for_offenders(&offenders).contains("No profile export archives"));
}

#[test]
fn root_profile_archives_fail_by_path_without_contents() {
    // test_root_profile_archive_fails_without_printing_contents: secret bytes
    // must never appear in the report, only the relative paths.
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("default.tar.gz"),
        b"profile webhook secret must never be printed",
    )
    .expect("write");
    fs::write(dir.path().join("backup.TGZ"), b"another archive").expect("write");

    let offenders = find_forbidden_profile_archives(dir.path()).expect("walk");
    assert_eq!(offenders.len(), 2);
    let report = report_for_offenders(&offenders);
    assert!(report.contains(FORBIDDEN_HEADER));
    assert!(report.contains("default.tar.gz"));
    assert!(report.contains("backup.TGZ"));
    assert!(!report.contains("profile webhook secret"));
    assert!(!report.contains("another archive"));
    assert!(report.contains(REMEDIATION_MESSAGE));
}

#[test]
fn nested_profile_archive_is_also_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir(dir.path().join("fixtures")).expect("mkdir");
    fs::write(
        dir.path().join("fixtures").join("fixture.tar.gz"),
        b"test fixture",
    )
    .expect("write");

    let offenders = find_forbidden_profile_archives(dir.path()).expect("walk");
    assert_eq!(
        offenders
            .iter()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect::<Vec<_>>(),
        ["fixtures/fixture.tar.gz"]
    );
}

#[test]
fn skipped_directories_are_never_descended_into() {
    let dir = tempfile::tempdir().expect("tempdir");
    for skipped in [".git", ".venv", "venv", "node_modules", "__pycache__"] {
        let inner = dir.path().join(skipped);
        fs::create_dir(&inner).expect("mkdir");
        fs::write(inner.join("hidden.tar.gz"), b"x").expect("write");
    }
    let offenders = find_forbidden_profile_archives(dir.path()).expect("walk");
    assert!(offenders.is_empty());
}

#[test]
fn non_directory_root_is_a_typed_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("not-a-dir");
    fs::write(&file, b"x").expect("write");
    let err = find_forbidden_profile_archives(&file).expect_err("must fail");
    assert!(
        err.to_string()
            .starts_with("repository root is not a directory:")
    );
}

#[test]
fn archive_named_directories_are_flagged_and_sorted_casefold() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("B.tar.gz"), b"x").expect("write");
    fs::write(dir.path().join("a.tgz"), b"x").expect("write");
    // Upstream checks dirnames as well as filenames: an archive-suffixed
    // directory is flagged (and still descended into).
    let archived_dir = dir.path().join("m.tar.gz");
    fs::create_dir(&archived_dir).expect("mkdir");
    fs::write(archived_dir.join("inner.txt"), b"x").expect("write");
    let offenders = find_forbidden_profile_archives(dir.path()).expect("walk");
    let names: Vec<String> = offenders
        .iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(names, ["a.tgz", "B.tar.gz", "m.tar.gz"]);
}

#[test]
fn suffix_match_is_case_insensitive_but_not_a_substring() {
    assert!(is_profile_archive_name("backup.TGZ"));
    assert!(is_profile_archive_name("DEFAULT.TAR.GZ"));
    assert!(!is_profile_archive_name("notes.tar.gz.bak"));
    assert!(!is_profile_archive_name("tgz"));
    assert_eq!(
        report_for_offenders(&[]),
        format!("{NO_ARCHIVES_MESSAGE}\n")
    );
}
