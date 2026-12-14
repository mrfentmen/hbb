//! Parity tests for `scripts/add_contributor.py` @ a6d60ed, mirroring
//! upstream `tests/scripts/test_contributor_map.py` (the `add_contributor.py`
//! CLI-behavior section) plus the validation edges from the module regexes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use hermes_tools::add_contributor::{
    add_contributor, added_message, case_collision, is_valid_email, is_valid_login,
    join_comment, normalize_login, read_mapping_file, AddError, AddOutcome, PRESENT_MESSAGE,
    USAGE,
};

fn no_legacy(_: &str) -> Option<String> {
    None
}

fn emails_dir() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("contributors").join("emails");
    (tmp, dir)
}

fn legacy_map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

#[test]
fn usage_names_email_login_and_comment() {
    assert!(USAGE.contains("<email>"), "{USAGE}");
    assert!(USAGE.contains("<github-login>"), "{USAGE}");
    assert!(USAGE.contains("[comment...]"), "{USAGE}");
    assert_eq!(PRESENT_MESSAGE, "present");
}

#[test]
fn email_validation_matches_upstream_character_class() {
    for valid in [
        "new@example.com",
        "cli@example.com",
        "a@b",
        "a@b@c",
        "122438640+ragingbulld@users.noreply.github.com",
        "  spaced@example.com  ".trim(),
    ] {
        assert!(is_valid_email(valid), "{valid:?}");
    }
    for invalid in [
        "",
        "no-at-sign",
        "@example.com",
        "user@",
        "@",
        "a/b@example.com",
        "user\\@example.com",
        "user @example.com",
        "user@exam ple.com",
        "user\n@example.com",
    ] {
        assert!(!is_valid_email(invalid), "{invalid:?}");
    }
}

#[test]
fn login_validation_matches_upstream_login_rule() {
    for valid in ["z", "zeta", "cliperson", "Roger--Han", "a-b", "a1-2b3"] {
        assert!(is_valid_login(valid), "{valid:?}");
    }
    assert!(is_valid_login(&"a".repeat(39)));
    for invalid in ["", "-abc", "abc-", "-", "a_b", "a b", "a@b", "zeta!"] {
        assert!(!is_valid_login(invalid), "{invalid:?}");
    }
    assert!(!is_valid_login(&"a".repeat(40)), "40 chars exceeds the cap");
}

#[test]
fn normalize_login_trims_and_strips_at_prefix() {
    assert_eq!(normalize_login("@zeta"), "zeta");
    assert_eq!(normalize_login("@@zeta"), "zeta");
    assert_eq!(normalize_login("  @zeta  "), "zeta");
    assert_eq!(normalize_login("zeta"), "zeta");
}

#[test]
fn read_mapping_file_returns_first_non_comment_line() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("jane@example.com");
    std::fs::write(&path, "# salvage PR #1\njanedoe\n# trailing note\n").expect("write");
    assert_eq!(read_mapping_file(&path).as_deref(), Some("janedoe"), "upstream loader test row");
}

#[test]
fn read_mapping_file_strips_bom_and_ignores_blanks() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("bom@example.com");
    std::fs::write(&path, "\u{FEFF}\n  \n# note\nlogin\n").expect("write");
    assert_eq!(read_mapping_file(&path).as_deref(), Some("login"));

    let empty = tmp.path().join("empty@example.com");
    std::fs::write(&empty, "# only comments\n\n").expect("write");
    assert_eq!(read_mapping_file(&empty), None);
    assert_eq!(read_mapping_file(&tmp.path().join("missing")), None);
}

#[test]
fn add_creates_mapping_file_with_comment() {
    let (_tmp, dir) = emails_dir();
    let outcome = add_contributor(
        &dir,
        "new@example.com",
        "newperson",
        "PR #999 salvage",
        &no_legacy,
    )
    .expect("add succeeds");
    assert_eq!(outcome, AddOutcome::Added);
    let path = dir.join("new@example.com");
    assert!(path.is_file());
    assert_eq!(read_mapping_file(&path).as_deref(), Some("newperson"));
    let body = std::fs::read_to_string(&path).expect("read body");
    assert!(body.contains("# PR #999 salvage"), "{body:?}");
    assert_eq!(
        added_message("new@example.com", "newperson"),
        "added: contributors/emails/new@example.com -> newperson"
    );
}

#[test]
fn add_without_comment_writes_login_only() {
    let (_tmp, dir) = emails_dir();
    add_contributor(&dir, "plain@example.com", "plainuser", "", &no_legacy).expect("add");
    let body = std::fs::read_to_string(dir.join("plain@example.com")).expect("read");
    assert_eq!(body, "plainuser\n");
}

#[test]
fn add_is_idempotent_for_same_login() {
    let (_tmp, dir) = emails_dir();
    add_contributor(&dir, "same@example.com", "sameuser", "", &no_legacy).expect("first add");
    let outcome =
        add_contributor(&dir, "same@example.com", "sameuser", "", &no_legacy).expect("present");
    assert_eq!(outcome, AddOutcome::Present);
}

#[test]
fn add_refuses_different_login_for_same_email() {
    let (_tmp, dir) = emails_dir();
    add_contributor(&dir, "taken@example.com", "first", "", &no_legacy).expect("first add");
    let err = add_contributor(&dir, "taken@example.com", "second", "", &no_legacy)
        .expect_err("conflict must fail");
    assert_eq!(err.exit_code(), 1);
    assert!(err.to_string().contains("already maps to"), "{err}");
    assert!(err.to_string().contains("'first'"), "{err}");
    assert_eq!(std::fs::read_to_string(dir.join("taken@example.com")).expect("read"), "first\n");
}

#[test]
fn add_refuses_login_conflicting_with_legacy_map() {
    let (_tmp, dir) = emails_dir();
    let legacy = legacy_map(&[("old@example.com", "oldlogin")]);
    let err = add_contributor(
        &dir,
        "old@example.com",
        "oldloginx",
        "",
        &|email| legacy.get(email).cloned(),
    )
    .expect_err("legacy conflict must fail");
    assert_eq!(err, AddError::AlreadyMapped {
        email: "old@example.com".to_string(),
        existing: "oldlogin".to_string(),
        asked: "oldloginx".to_string(),
    });
    assert_eq!(err.exit_code(), 1);
    assert!(!dir.join("old@example.com").exists());
}

#[test]
fn add_accepts_legacy_login_as_present() {
    let (_tmp, dir) = emails_dir();
    let legacy = legacy_map(&[("old@example.com", "oldlogin")]);
    let outcome = add_contributor(
        &dir,
        "old@example.com",
        "oldlogin",
        "",
        &|email| legacy.get(email).cloned(),
    )
    .expect("legacy same login is present");
    assert_eq!(outcome, AddOutcome::Present);
    assert!(!dir.join("old@example.com").exists());
}

#[test]
fn add_accepts_legacy_consecutive_hyphen_login() {
    // Legacy GitHub accounts with consecutive hyphens are real (Roger--Han);
    // current signup rules forbid them but existing logins remain valid.
    let (_tmp, dir) = emails_dir();
    add_contributor(&dir, "roger.hanhong@gmail.com", "Roger--Han", "", &no_legacy)
        .expect("consecutive hyphens are valid");
    let body = std::fs::read_to_string(dir.join("roger.hanhong@gmail.com")).expect("read");
    assert!(body.ends_with("Roger--Han\n"), "{body:?}");
}

#[test]
fn add_strips_at_prefix() {
    let (_tmp, dir) = emails_dir();
    add_contributor(&dir, "z@z.com", "@zeta", "", &no_legacy).expect("add");
    assert_eq!(read_mapping_file(&dir.join("z@z.com")).as_deref(), Some("zeta"));
}

#[test]
fn add_refuses_case_collision_even_for_same_login() {
    // The mapping key IS the filename: two emails differing only in case are
    // the same file on Windows/macOS, so the add is refused either way.
    let (_tmp, dir) = emails_dir();
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("Foo@Example.com"), "foouser\n").expect("seed");
    let err = add_contributor(&dir, "foo@example.com", "foouser", "", &no_legacy)
        .expect_err("case collision must fail");
    assert_eq!(err.exit_code(), 1);
    assert!(err.to_string().contains("Foo@Example.com"), "{err}");
    let names: Vec<String> = std::fs::read_dir(&dir)
        .expect("readdir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["Foo@Example.com".to_string()]);
    // Exact-case re-add is the ordinary idempotent path.
    let outcome =
        add_contributor(&dir, "Foo@Example.com", "foouser", "", &no_legacy).expect("present");
    assert_eq!(outcome, AddOutcome::Present);
}

#[test]
fn case_collision_uses_casefold_for_eszett() {
    // casefold, not lower: ß folds to ss as on macOS/Windows filesystems.
    let (_tmp, dir) = emails_dir();
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("strasse@example.com"), "someone\n").expect("seed");
    assert_eq!(case_collision(&dir, "STRASSE@example.com").as_deref(), Some("strasse@example.com"));
    assert_eq!(case_collision(&dir, "straße@example.com").as_deref(), Some("strasse@example.com"));
    assert_eq!(case_collision(&dir, "strasse@example.com"), None);
    assert_eq!(case_collision(Path::new("/nonexistent-dir-xyz"), "a@b"), None);
}

#[test]
fn validation_failures_exit_2_and_write_nothing() {
    let (_tmp, dir) = emails_dir();
    let bad_email =
        add_contributor(&dir, "not-an-email", "someone", "", &no_legacy).expect_err("bad email");
    assert_eq!(bad_email.exit_code(), 2);
    assert!(bad_email.to_string().contains("commit-author email"), "{bad_email}");
    let bad_login =
        add_contributor(&dir, "ok@example.com", "-bad-", "", &no_legacy).expect_err("bad login");
    assert_eq!(bad_login.exit_code(), 2);
    assert!(bad_login.to_string().contains("valid GitHub login"), "{bad_login}");
    // A slash in the email is rejected before any path join, so no file
    // escapes the mapping directory.
    let traversal =
        add_contributor(&dir, "../evil@example.com", "evil", "", &no_legacy).expect_err("slash");
    assert_eq!(traversal, AddError::InvalidEmail("../evil@example.com".to_string()));
    assert!(!dir.exists());
}

#[test]
fn join_comment_matches_argv_splat() {
    assert_eq!(join_comment(&[]), "");
    assert_eq!(join_comment(&["via", "subprocess"]), "via subprocess");
    assert_eq!(join_comment(&["PR", "#999", "salvage"]), "PR #999 salvage");
}

#[test]
fn undecodable_existing_file_aborts_instead_of_overwriting() {
    let (_tmp, dir) = emails_dir();
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("bin@example.com"), b"\xff\xfe\n").expect("seed");
    let err = add_contributor(&dir, "bin@example.com", "someone", "", &no_legacy)
        .expect_err("undecodable file must abort");
    assert_eq!(err.exit_code(), 1);
}
