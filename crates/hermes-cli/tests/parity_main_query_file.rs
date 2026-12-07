//! Rust parity tests for `hermes_cli.main_query_file` @ a6d60ed.
//!
//! // PARITY: hermes_cli/main_query_file.py @ a6d60ed
//!
//! No dedicated upstream test file at pin; these cases pin the documented
//! `--query-file` transport contract.

use std::io::Cursor;

use hermes_cli::{query_file_error_message, read_query_file, QUERY_FILE_EXIT_CODE};

// TIER: unit — no query file leaves an inline query untouched and never reads stdin.
#[test]
fn unit_no_query_file_uses_inline_query() {
    let mut stdin = Cursor::new(b"ignored".to_vec());
    assert_eq!(
        read_query_file(None, Some("inline"), &mut stdin),
        Ok(Some("inline".to_string()))
    );
    assert_eq!(
        read_query_file(Some(""), None, &mut stdin),
        Ok(None)
    );
}

// TIER: unit — '-' reads the query from stdin, including whitespace-only content.
#[test]
fn unit_stdin_query_file() {
    let mut stdin = Cursor::new(b"  hello agent  ".to_vec());
    assert_eq!(
        read_query_file(Some("-"), None, &mut stdin),
        Ok(Some("  hello agent  ".to_string()))
    );
}

// TIER: mock — a real file is read with BOM stripped and replacements for bad bytes.
#[test]
fn mock_file_query_with_bom_and_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("query.txt");
    std::fs::write(&path, b"\xef\xbb\xbfhello\xff world").unwrap();
    let mut stdin = Cursor::new(Vec::new());
    let path = path.to_str().unwrap();
    assert_eq!(
        read_query_file(Some(path), None, &mut stdin),
        Ok(Some("hello\u{fffd} world".to_string()))
    );
}

// TIER: unit — conflicting flags, unreadable files and empty queries are refused with exit 2.
#[test]
fn unit_query_file_failures() {
    let mut stdin = Cursor::new(Vec::new());
    let conflict = read_query_file(Some("-"), Some("inline"), &mut stdin).unwrap_err();
    assert_eq!(QUERY_FILE_EXIT_CODE, 2);
    assert_eq!(
        query_file_error_message(&conflict),
        "Error: -q/--query and --query-file are mutually exclusive"
    );

    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.txt");
    let missing = missing.to_str().unwrap();
    let error = read_query_file(Some(missing), None, &mut stdin).unwrap_err();
    assert!(query_file_error_message(&error).contains("cannot read --query-file"));

    let empty = dir.path().join("empty.txt");
    std::fs::write(&empty, "  \n").unwrap();
    let error = read_query_file(Some(empty.to_str().unwrap()), None, &mut stdin).unwrap_err();
    assert_eq!(
        query_file_error_message(&error),
        format!("Error: --query-file {} is empty", empty.to_str().unwrap())
    );
}
