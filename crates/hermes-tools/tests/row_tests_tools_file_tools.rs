//! Parity oracles for inventory key `tests.tools.test_file_tools`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_file_tools.py —
//! write/read round trip, read line ranges, edit single-occurrence/rejects
//! ambiguity, traversal and secret-file guards. Those cases are exercised
//! against the real local file tools (guard + write + read + edit), not a
//! fixture-backed success path.

use std::fs;
use std::path::PathBuf;

use hermes_tools::edit::{count_matches, replace};
use hermes_tools::guard::Sandbox;
use hermes_tools::read::{read, ReadRequest};
use hermes_tools::write::write;

fn sandbox(dir: &std::path::Path) -> Sandbox {
    Sandbox::new(dir).expect("sandbox root")
}

#[test]
fn write_then_read_roundtrip_uses_numbered_lines() {
    // Upstream: read/write happy-path cases.
    let dir = tempfile::tempdir().expect("tempdir");
    let sandbox = sandbox(dir.path());
    let path = PathBuf::from("notes.txt");
    write(&sandbox, &path, b"alpha\nbeta\ngamma\n").expect("write");
    let result = read(&sandbox, &ReadRequest::whole(path)).expect("read");
    let lines: Vec<(&u64, &String)> = result
        .lines
        .iter()
        .map(|line| (&line.number, &line.text))
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].0, &1);
    assert_eq!(lines[0].1, "alpha");
    assert_eq!(lines[2].1, "gamma");
    assert_eq!(result.total_lines, 3);
}

#[test]
fn read_line_ranges_are_inclusive_and_bounded() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sandbox = sandbox(dir.path());
    let path = PathBuf::from("ranges.txt");
    write(&sandbox, &path, b"one\ntwo\nthree\nfour\n").expect("write");
    let mut request = ReadRequest::whole(path);
    request.start_line = 2;
    request.limit = Some(2);
    let result = read(&sandbox, &request).expect("read");
    let text: Vec<&str> = result.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(text, vec!["two", "three"]);
    assert_eq!(result.total_lines, 4);
}

#[test]
fn edit_replaces_a_single_match_and_refuses_ambiguity() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sandbox = sandbox(dir.path());
    let path = PathBuf::from("edit.txt");
    write(&sandbox, &path, b"old value here\n").expect("write");
    assert_eq!(count_matches(&sandbox, &path, "old").expect("count"), 1);
    replace(&sandbox, &path, "old", "new", None).expect("replace");
    assert_eq!(
        fs::read_to_string(dir.path().join("edit.txt")).expect("read"),
        "new value here\n"
    );

    write(&sandbox, &path, b"dup dup\n").expect("rewrite");
    assert_eq!(count_matches(&sandbox, &path, "dup").expect("count"), 2);
    assert!(replace(&sandbox, &path, "dup", "single", None).is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("edit.txt")).expect("read"),
        "dup dup\n"
    );
}

#[test]
fn sandbox_rejects_traversal_and_secret_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sandbox = sandbox(dir.path());
    assert!(write(&sandbox, &PathBuf::from("../escape.txt"), b"x").is_err());
    assert!(write(&sandbox, &PathBuf::from("/tmp/outside.txt"), b"x").is_err());
    assert!(read(&sandbox, &ReadRequest::whole(PathBuf::from(".env"))).is_err());
    assert!(read(&sandbox, &ReadRequest::whole(PathBuf::from("missing.txt"))).is_err());
}
