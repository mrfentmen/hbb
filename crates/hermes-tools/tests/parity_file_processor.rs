//! Parity oracles for
//! `optional-skills/mcp/fastmcp/templates/file_processor.py` @ a6d60ed.
//! Upstream ships no dedicated test; every assertion below pins the
//! template's observable contract line by line.

use std::fs;

use hermes_tools::file_processor::{
    expand_path, read_file_resource, read_text_file, search_text_file,
    summarize_text_file, summarize_text_file_with_default, DEFAULT_MAX_MATCHES,
    DEFAULT_PREVIEW_CHARS, SERVER_NAME_TEMPLATE,
};
use hermes_tools::file_processor::{search_text_file_with_default, FileProcessorError};

fn write(path: &std::path::Path, contents: &[u8]) {
    fs::write(path, contents).expect("fixture write");
}

fn assert_std_error<E: std::error::Error>(_: &E) {}

#[test]
fn template_defaults_match_upstream_signature() {
    assert_eq!(SERVER_NAME_TEMPLATE, "__SERVER_NAME__");
    assert_eq!(DEFAULT_PREVIEW_CHARS, 1200);
    assert_eq!(DEFAULT_MAX_MATCHES, 20);
}

#[test]
fn missing_file_reports_expanded_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("nope.txt");
    let want = missing.to_string_lossy().into_owned();
    let err = read_text_file(&want).expect_err("missing reads fail");
    assert_eq!(err, FileProcessorError::NotFound(want.clone()));
    assert_eq!(err.to_string(), format!("File not found: {want}"));
    assert_std_error(&err);
}

#[test]
fn non_utf8_reports_typed_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("bin.dat");
    write(&path, &[0xff, 0xfe, 0x00, b'a']);
    let s = path.to_string_lossy().into_owned();
    let err = read_text_file(&s).expect_err("binary reads fail");
    assert_eq!(err, FileProcessorError::NotUtf8(s.clone()));
    assert_eq!(err.to_string(), format!("File is not valid UTF-8 text: {s}"));
}

#[test]
fn summarize_counts_chars_lines_and_full_preview() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("note.txt");
    write(&path, "hello\nworld\n".as_bytes());
    let s = path.to_string_lossy().into_owned();
    let summary = summarize_text_file(&s, 1200).expect("summarize");
    assert_eq!(summary.path, s);
    assert_eq!(summary.characters, "hello\nworld\n".chars().count());
    assert_eq!(summary.lines, 2);
    assert_eq!(summary.preview, "hello\nworld\n");
}

#[test]
fn summarize_truncates_preview_by_chars_not_bytes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("uni.txt");
    write(&path, "héllo wörld".as_bytes());
    let s = path.to_string_lossy().into_owned();
    let summary = summarize_text_file(&s, 5).expect("summarize");
    assert_eq!(summary.characters, 11);
    assert_eq!(summary.lines, 1);
    assert_eq!(summary.preview, "héllo");
    // Full counts survive truncation.
    let full = summarize_text_file_with_default(&s).expect("default");
    assert_eq!(full.preview, "héllo wörld");
}

#[test]
fn summarize_handles_crlf_and_bare_cr_like_splitlines() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("eol.txt");
    write(&path, "a\r\nb\rc\nd".as_bytes());
    let s = path.to_string_lossy().into_owned();
    let summary = summarize_text_file(&s, 1200).expect("summarize");
    assert_eq!(summary.lines, 4);
    assert_eq!(summary.characters, "a\r\nb\rc\nd".chars().count());
}

#[test]
fn search_is_case_insensitive_with_line_numbers() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("log.txt");
    write(&path, "Alpha one\nbeta two\nALPHA three\n".as_bytes());
    let s = path.to_string_lossy().into_owned();
    let found = search_text_file(&s, "alpha", 20).expect("search");
    assert_eq!(found.path, s);
    assert_eq!(found.needle, "alpha");
    assert_eq!(found.matches.len(), 2);
    assert_eq!(found.matches[0].line_number, 1);
    assert_eq!(found.matches[0].line, "Alpha one");
    assert_eq!(found.matches[1].line_number, 3);
    assert_eq!(found.matches[1].line, "ALPHA three");
}

#[test]
fn search_caps_at_max_matches_like_upstream_break() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("many.txt");
    write(&path, "hit 1\nhit 2\nhit 3\n".as_bytes());
    let s = path.to_string_lossy().into_owned();
    let found = search_text_file(&s, "hit", 2).expect("search");
    assert_eq!(found.matches.len(), 2);
    assert_eq!(found.matches[1].line_number, 2);
    // Default wrapper uses the upstream 20.
    let all = search_text_file_with_default(&s, "hit").expect("default search");
    assert_eq!(all.matches.len(), 3);
}

#[test]
fn search_no_match_is_empty_and_empty_needle_matches_lines() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("empty.txt");
    write(&path, "a\nb\n".as_bytes());
    let s = path.to_string_lossy().into_owned();
    let none = search_text_file(&s, "zzz", 20).expect("search");
    assert!(none.matches.is_empty());
    // Python `"" in line` is always true: every line matches up to the cap.
    let every = search_text_file(&s, "", 20).expect("search");
    assert_eq!(every.matches.len(), 2);
}

#[test]
fn resource_read_matches_plain_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("res.txt");
    write(&path, "resource body\n".as_bytes());
    let s = path.to_string_lossy().into_owned();
    assert_eq!(
        read_file_resource(&s).expect("resource"),
        read_text_file(&s).expect("read")
    );
}

#[test]
fn expand_path_passes_plain_paths_through_and_expands_tilde() {
    assert_eq!(expand_path("relative/x.txt"), "relative/x.txt");
    assert_eq!(expand_path("/abs/x.txt"), "/abs/x.txt");
    let expanded = expand_path("~/x.txt");
    assert!(!expanded.starts_with('~'), "{expanded}");
}
