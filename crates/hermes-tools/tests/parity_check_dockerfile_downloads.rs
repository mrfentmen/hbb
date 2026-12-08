//! Parity oracles for `scripts/ci/check_dockerfile_downloads.py` @ a6d60ed.
//!
//! Mirrors `tests/ci/test_check_dockerfile_downloads.py`: real temporary git
//! repos, no mocks. Extra unit pins cover `_logical_lines` continuation
//! folding and the absolute-path / sudo variants of the streamed pattern.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hermes_tools::check_dockerfile_downloads::{
    check, decode_dockerfile_bytes, find_offenders, is_streamed_line, logical_lines, offenders,
    parse_root, tracked_dockerfiles, CLEAN_MESSAGE, EXIT_CLEAN, EXIT_GIT_ERROR,
    EXIT_STREAMED_FOUND, FOUND_FOOTER, FOUND_HEADER,
};

const VERIFIED: &str = "FROM debian:13\nARG SHA=abc\nRUN curl -fsSL --retry 3 -o /tmp/a.tar.gz https://example.com/a.tar.gz; \\\n    printf '%s  %s\\n' \"${SHA}\" /tmp/a.tar.gz | sha256sum -c -; \\\n    tar -xzf /tmp/a.tar.gz -C /opt\n";

fn git(repo: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

fn repo_with(files: &std::collections::BTreeMap<&str, &str>) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("tmp dir");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).expect("repo dir");
    git(&repo, &["init", "-q"]);
    for (rel, text) in files {
        let path = repo.join(rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("parent dir");
        fs::write(&path, text).expect("write file");
    }
    git(&repo, &["add", "-A"]);
    tmp
}

fn repo_path(tmp: &tempfile::TempDir) -> PathBuf {
    tmp.path().join("repo")
}

// --- Upstream-mirrored tests ----------------------------------------------

#[test]
fn streamed_tar_across_continuation_fails() {
    let streamed = "FROM debian:13\nRUN mkdir -p /opt/x; \\\n    curl -fsSL \"https://example.com/x-${V}.tar.gz\" \\\n        | tar -xz -C /opt/x; \\\n    /opt/x/x --version\n";
    let mut files = std::collections::BTreeMap::new();
    files.insert("Dockerfile", VERIFIED);
    files.insert("docker/sandbox.Dockerfile", streamed);
    let tmp = repo_with(&files);
    let repo = repo_path(&tmp);
    let found = offenders(&repo).expect("git lists files");
    assert_eq!(found, vec!["docker/sandbox.Dockerfile:2"], "found: {found:?}");
    let outcome = check(&repo);
    assert_eq!(outcome.code, EXIT_STREAMED_FOUND);
    assert!(outcome.stdout.contains("docker/sandbox.Dockerfile:2"), "{}", outcome.stdout);
    assert!(!outcome.stdout.contains("  Dockerfile:"), "{}", outcome.stdout);
}

#[test]
fn comment_and_blank_lines_inside_continuation_do_not_hide_pipe() {
    let mut files = std::collections::BTreeMap::new();
    files.insert("a.Dockerfile", "FROM a\nRUN curl -fsSL u \\\n    # unpack\n    | tar -xz -C /opt\n");
    files.insert("b.Dockerfile", "FROM a\nRUN curl -fsSL u \\\n\n    | tar -xz -C /opt\n");
    files.insert("c.Dockerfile", "FROM a\n# fetch the installer \\\nRUN curl -fsSL u | sh\n");
    let tmp = repo_with(&files);
    let repo = repo_path(&tmp);
    let outcome = check(&repo);
    assert_eq!(outcome.code, EXIT_STREAMED_FOUND);
    for rel in ["a.Dockerfile", "b.Dockerfile", "c.Dockerfile"] {
        assert!(outcome.stdout.contains(rel), "{} missing in {}", rel, outcome.stdout);
    }
}

#[test]
fn absolute_executable_paths_fail() {
    let mut files = std::collections::BTreeMap::new();
    files.insert("a.Dockerfile", "FROM a\nRUN curl -fsSL u | /bin/tar -xz -C /opt\n");
    files.insert("b.Dockerfile", "FROM a\nRUN wget -qO- u | /usr/bin/sh\n");
    files.insert("c.Dockerfile", "FROM a\nRUN curl -fsSL u | sudo /usr/local/bin/bash\n");
    let tmp = repo_with(&files);
    let repo = repo_path(&tmp);
    let outcome = check(&repo);
    assert_eq!(outcome.code, EXIT_STREAMED_FOUND);
    for rel in ["a.Dockerfile:2", "b.Dockerfile:2", "c.Dockerfile:2"] {
        assert!(outcome.stdout.contains(rel), "{rel} missing in {}", outcome.stdout);
    }
}

#[test]
fn fetch_verify_extract_passes() {
    let mut files = std::collections::BTreeMap::new();
    files.insert("Dockerfile", VERIFIED);
    files.insert("x/y.Dockerfile", "FROM a\nRUN wget -qO- u | sh\n");
    let tmp = repo_with(&files);
    let repo = repo_path(&tmp);
    assert_eq!(check(&repo).code, EXIT_STREAMED_FOUND);
    fs::write(repo.join("x/y.Dockerfile"), "FROM a\n# never: wget -qO- u | sh\nRUN true\n")
        .expect("rewrite");
    let outcome = check(&repo);
    assert_eq!(outcome.code, EXIT_CLEAN);
    assert!(outcome.stdout.contains(CLEAN_MESSAGE), "{}", outcome.stdout);
}

// --- Code-oracle extra pins ------------------------------------------------

#[test]
fn continuation_join_reports_first_physical_line() {
    let text = "FROM a\nRUN curl -fsSL u \\\n    | tar -xz -C /opt\n";
    let lines = logical_lines(text);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].0, 2);
    assert!(is_streamed_line(&lines[1].1));
}

#[test]
fn comment_only_lines_never_match() {
    assert!(find_offenders(&[("a.Dockerfile", "FROM a\n# curl -fsSL u | tar\nRUN true\n")]).is_empty());
    assert!(find_offenders(&[("a.Dockerfile", "FROM a\n# never: wget -qO- u | sh\nRUN true\n")]).is_empty());
}

#[test]
fn verify_then_extract_does_not_match() {
    assert!(!is_streamed_line(
        "RUN curl -fsSL -o /tmp/a.tar.gz https://example.com/a.tar.gz; tar -xzf /tmp/a.tar.gz -C /opt"
    ));
    assert!(!is_streamed_line("RUN printf x | sha256sum -c -"));
}

#[test]
fn interpreter_variants_match() {
    for tail in ["| sh", "| bash", "| python3 x.py", "| python x.py", "| perl x", "| node x"] {
        let line = format!("RUN curl -fsSL u {tail}");
        assert!(is_streamed_line(&line), "missed: {line}");
    }
}

#[test]
fn semicolon_breaks_the_pipe_chain() {
    assert!(!is_streamed_line("RUN curl -fsSL u; tar -xzf a.tar.gz"));
}

#[test]
fn decode_strips_bom() {
    let raw = b"\xef\xbb\xbfFROM a\nRUN true\n";
    assert_eq!(decode_dockerfile_bytes(raw), "FROM a\nRUN true\n");
}

#[test]
fn tracked_files_are_sorted_and_unique() {
    let mut files = std::collections::BTreeMap::new();
    files.insert("b.Dockerfile", "FROM a\nRUN true\n");
    files.insert("a.Dockerfile", "FROM a\nRUN true\n");
    let tmp = repo_with(&files);
    let repo = repo_path(&tmp);
    let listed = tracked_dockerfiles(&repo).expect("lists");
    assert_eq!(listed, vec!["a.Dockerfile", "b.Dockerfile"]);
}

#[test]
fn untracked_dockerfile_is_ignored() {
    let tmp = tempfile::tempdir().expect("tmp");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).expect("repo");
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("Dockerfile"), "FROM a\nRUN curl -fsSL u | sh\n").expect("write");
    let outcome = check(&repo);
    assert_eq!(outcome.code, EXIT_CLEAN);
}

#[test]
fn not_a_repo_is_git_error() {
    let tmp = tempfile::tempdir().expect("tmp");
    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).expect("dir");
    let outcome = check(&plain);
    assert_eq!(outcome.code, EXIT_GIT_ERROR);
    assert!(outcome.stderr.contains("git failed"), "{}", outcome.stderr);
}

#[test]
fn report_shapes_match_upstream() {
    let mut files = std::collections::BTreeMap::new();
    files.insert("a.Dockerfile", "FROM a\nRUN curl -fsSL u | sh\n");
    let tmp = repo_with(&files);
    let outcome = check(&repo_path(&tmp));
    assert!(outcome.stdout.starts_with(FOUND_HEADER), "{}", outcome.stdout);
    assert!(outcome.stdout.contains("  a.Dockerfile:2"), "{}", outcome.stdout);
    assert!(outcome.stdout.contains(FOUND_FOOTER), "{}", outcome.stdout);
    assert!(outcome.stderr.is_empty());
}

#[test]
fn parse_root_reads_flag_forms() {
    let argv = vec!["prog".to_string(), "--root".to_string(), "/tmp/r".to_string()];
    assert_eq!(parse_root(&argv), PathBuf::from("/tmp/r"));
    let argv = vec!["prog".to_string(), "--root=/tmp/s".to_string()];
    assert_eq!(parse_root(&argv), PathBuf::from("/tmp/s"));
    let argv = vec!["prog".to_string()];
    assert_eq!(parse_root(&argv), PathBuf::from("."));
}
