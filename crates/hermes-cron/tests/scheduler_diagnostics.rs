//! Rust parity test for `cron.scheduler_diagnostics` @ a6d60ed.
//!
//! Mirrors `tests/cron/test_run_error_diagnostics.py`: failure detail belongs
//! in the local run document (redacted), while the channel-facing summary
//! stays terse. Also pins the worker-stderr suffix behavior the scheduler
//! uses when a restart-safe worker dies before its ownership acknowledgement.

use std::error::Error;
use std::fmt;
use std::fs;

use hermes_cron::{external_worker_stderr_tail, format_run_error, WORKER_STDERR_TAIL_CHARS};

#[derive(Debug)]
struct ConnectionFailure(String);

impl fmt::Display for ConnectionFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for ConnectionFailure {}

#[derive(Debug)]
struct SetupFailure(String, ConnectionFailure);

impl fmt::Display for SetupFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for SetupFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.1)
    }
}

#[test]
fn run_error_persists_redacted_cause_but_returns_summary() {
    let cause = ConnectionFailure(
        "ConnectionError: https://user:password@localhost/api?token=secret-token".into(),
    );
    let error = SetupFailure("RuntimeError: Connection error.".into(), cause);

    let saved = format_run_error(&error);
    assert!(saved.starts_with("## Error\n\n```\n"));
    assert!(saved.ends_with("\n```\n"));
    assert!(saved.contains("Traceback (most recent call last)"));
    assert!(saved.contains(
        "The above exception was the direct cause of the following exception"
    ));
    // Inner cause first, outer error last — traceback.format_exception order.
    assert!(saved.find("ConnectionError").unwrap() < saved.find("RuntimeError").unwrap());
    assert!(saved.contains("ConnectionError"));
    assert!(saved.contains("localhost"));
    assert!(saved.contains("user:***@"));
    assert!(saved.contains("token=***"));
    assert!(!saved.contains("password"));
    assert!(!saved.contains("secret-token"));

    let summary = error.to_string();
    assert_eq!(summary, "RuntimeError: Connection error.");
    assert!(!summary.contains("password"));
}

#[test]
fn stderr_tail_empty_when_missing_or_blank() {
    let dir = tempfile::tempdir().expect("temp dir");
    assert_eq!(external_worker_stderr_tail(&dir.path().join("missing.log")), "");

    let blank = dir.path().join("blank.log");
    fs::write(&blank, b"\xEF\xBB\xBF \n\t").expect("write");
    assert_eq!(external_worker_stderr_tail(&blank), "");
}

#[test]
fn stderr_tail_strips_bom_and_replaces_invalid_utf8() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("worker.log");
    let bytes = [&[0xEF, 0xBB, 0xBF][..], &b"worker died: \xFF\n"[..]].concat();
    fs::write(&path, bytes).expect("write");

    assert_eq!(
        external_worker_stderr_tail(&path),
        "; worker stderr: worker died: \u{FFFD}"
    );
}

#[test]
fn stderr_tail_keeps_last_1500_chars_with_ellipsis() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("long.log");
    let text = format!("{}\n{}", "x".repeat(50), "y".repeat(WORKER_STDERR_TAIL_CHARS));
    fs::write(&path, text).expect("write");

    let out = external_worker_stderr_tail(&path);
    let prefix = "; worker stderr: …";
    assert!(out.starts_with(prefix));
    let tail = &out[prefix.len()..];
    assert_eq!(tail.chars().count(), WORKER_STDERR_TAIL_CHARS);
    assert!(tail.chars().all(|c| c == 'y'));
    assert!(!out.contains('x'));
}

#[test]
fn stderr_tail_redacts_url_credentials() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("worker.log");
    fs::write(
        &path,
        "ImportError at https://user:password@localhost/api?token=secret-token",
    )
    .expect("write");

    let out = external_worker_stderr_tail(&path);
    assert!(out.starts_with(
        "; worker stderr: ImportError at https://user:***@localhost/api?token=***"
    ));
    assert!(!out.contains("password"));
    assert!(!out.contains("secret-token"));
}
