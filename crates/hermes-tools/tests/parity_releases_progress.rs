//! Parity oracles for `scripts/releases/progress.py` @ a6d60ed.
//! Upstream: `tests/scripts/test_release_progress.py` (4 tests). Elapsed
//! times are formatted with fixed values (no wall-clock reads); only the
//! `LoggedRun` invoke paths measure with `Instant`, and those assertions use
//! substrings exactly like the upstream `capsys` checks.

use hermes_tools::releases_progress::{
    LoggedRun, count_output_lines, describe_command, format_error, format_group_end,
    format_group_failure, format_group_open, format_group_success, format_notice, format_run_failure,
    format_run_ok, format_run_start, format_warning, ARG_LIMIT,
};
use std::fmt;

#[test]
fn arg_limit_matches_upstream() {
    assert_eq!(ARG_LIMIT, 160);
}

#[test]
fn annotations_render_with_and_without_title() {
    assert_eq!(format_notice("hi", None), "::notice::hi");
    assert_eq!(format_notice("hi", Some("Stable")), "::notice title=Stable::hi");
    assert_eq!(format_warning("w", None), "::warning::w");
    assert_eq!(
        format_warning("w", Some("Feeds")),
        "::warning title=Feeds::w"
    );
    assert_eq!(format_error("e", None), "::error::e");
    assert_eq!(format_error("e", Some("Seq")), "::error title=Seq::e");
    // Python `if title` treats "" as absent.
    assert_eq!(format_notice("hi", Some("")), "::notice::hi");
}

#[test]
fn group_open_and_end_match_upstream_lines() {
    assert_eq!(format_group_open("Advance"), "::group::Advance");
    assert_eq!(format_group_end(), "::endgroup::");
}

#[test]
fn group_success_reports_elapsed() {
    assert_eq!(format_group_success("Advance", 1.23), "✓ Advance (1.2s)");
}

#[test]
fn group_failure_names_kind_and_message() {
    // tests/scripts/test_release_progress.py::test_group_balances_and_reports_failure
    let line = format_group_failure("Advance", 0.26, "RuntimeError", "nope");
    assert!(line.starts_with("✗ Advance failed after "), "{line}");
    assert!(line.contains("RuntimeError: nope"), "{line}");
}

#[test]
fn describe_command_joins_plain_args() {
    let argv = ["git".to_string(), "ls-remote".to_string(), "origin".to_string()];
    assert_eq!(describe_command(&argv), "git ls-remote origin");
    assert_eq!(
        format_run_start(&argv),
        "  $ git ls-remote origin"
    );
}

#[test]
fn long_arguments_are_cut_and_newlines_escaped() {
    // tests/scripts/test_release_progress.py::test_long_arguments_are_cut_and_newlines_escaped
    let long = format!("body={}\nmore", "x".repeat(500));
    let shown = describe_command(&[
        "gh".to_string(),
        "api".to_string(),
        "--raw-field".to_string(),
        long,
    ]);
    assert!(shown.contains("…(+"), "{shown}");
    assert!(!shown.contains('\n'), "{shown}");
    assert!(shown.chars().count() < 260, "{shown}");
    // 510-char value -> 160 kept, 350 reported.
    assert!(shown.contains("…(+350 chars)"), "{shown}");
    // A newline inside the kept window is escaped, never literal.
    assert_eq!(describe_command(&["a\nb".to_string()]), "a\\nb");
}

#[test]
fn short_values_pass_through_verbatim() {
    let exact = "y".repeat(ARG_LIMIT);
    assert_eq!(describe_command(&[exact.clone()]), exact);
    let over = "z".repeat(ARG_LIMIT + 1);
    assert!(describe_command(&[over]).contains("…(+1 chars)"));
}

#[test]
fn output_line_counts_match_upstream_quirk() {
    assert_eq!(count_output_lines(""), 0);
    assert_eq!(count_output_lines("a"), 1);
    assert_eq!(count_output_lines("a\nb"), 2);
    // Upstream counts trailing newline as one more line; pin the quirk.
    assert_eq!(count_output_lines("a\n"), 2);
}

#[test]
fn run_ok_uses_singular_and_zero_lines() {
    assert!(format_run_ok(0.04, "a\nb").contains("(2 lines)"));
    assert!(format_run_ok(0.04, "a").contains("(1 line)"));
    assert!(!format_run_ok(0.04, "a").contains("(1 lines)"));
    assert!(format_run_ok(0.04, "").contains("(0 lines)"));
    assert!(format_run_ok(0.04, "a\nb").contains("ok in"));
}

#[test]
fn run_failure_names_kind_and_message() {
    let line = format_run_failure(0.31, "CalledProcessError", "exit 128");
    assert!(line.contains("failed after"), "{line}");
    assert!(line.contains("CalledProcessError: exit 128"), "{line}");
}

#[test]
fn logged_run_logs_command_and_outcome() {
    // tests/scripts/test_release_progress.py::test_logged_run_logs_each_command_and_its_outcome
    let run = LoggedRun::new(|_: &[String]| Ok::<_, fmt::Error>("a\nb".to_string()));
    let mut lines: Vec<String> = Vec::new();
    let argv = ["git".to_string(), "ls-remote".to_string(), "origin".to_string()];
    let out = run.call(&argv, &mut |line: &str| lines.push(line.to_string()));
    assert_eq!(out.unwrap(), "a\nb");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "  $ git ls-remote origin");
    assert!(lines[1].contains("ok in"), "{}", lines[1]);
    assert!(lines[1].contains("(2 lines)"), "{}", lines[1]);
}

#[test]
fn rewrapping_does_not_double_log() {
    // Upstream: `logged_run(run) is run`. Here `rewrap` is identity by value:
    // one invoke still emits exactly the echo plus one outcome line.
    let run = LoggedRun::new(|_: &[String]| Ok::<_, fmt::Error>("x".to_string()));
    let run = run.rewrap();
    let mut lines: Vec<String> = Vec::new();
    run.call(&["true".to_string()], &mut |line: &str| {
        lines.push(line.to_string())
    })
    .unwrap();
    assert_eq!(lines.len(), 2);
}

#[derive(Debug)]
struct PushError;

impl fmt::Display for PushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "exit status: 128")
    }
}

impl std::error::Error for PushError {}

#[test]
fn logged_run_logs_failure_and_reraises() {
    // tests/scripts/test_release_progress.py::test_logged_run_logs_a_failure_and_reraises
    let run = LoggedRun::new(|_: &[String]| Err::<String, _>(PushError));
    let mut lines: Vec<String> = Vec::new();
    let argv = ["git".to_string(), "push".to_string()];
    let err = run
        .call(&argv, &mut |line: &str| lines.push(line.to_string()))
        .unwrap_err();
    assert_eq!(err.to_string(), "exit status: 128");
    assert_eq!(lines.len(), 2);
    assert!(lines[1].contains("failed after"), "{}", lines[1]);
    assert!(lines[1].contains("PushError"), "{}", lines[1]);
    assert!(lines[1].contains("exit status: 128"), "{}", lines[1]);
}
