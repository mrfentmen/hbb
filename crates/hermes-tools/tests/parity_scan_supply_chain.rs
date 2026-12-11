//! Parity oracles for scripts/ci/scan_supply_chain.py @ a6d60ed.
//!
//! Upstream has no dedicated test module for this CI script; these tests are
//! derived directly from the script's docstrings, inline comments, and the
//! exact regexes/branches in `numbered_added_lines`, `critical_findings`,
//! `unbounded_dependencies`, and `main`. Every assertion pins observable
//! upstream behavior, including the moved-line exclusion, the one-character
//! extras quirk, and the `MAX_MATCHES = 10` cap.

use hermes_tools::scan_supply_chain::{
    BOUNDS_REPORT_NAME, LOCKFILE_EXCLUDES, MAX_MATCHES, PATTERNS_REPORT_NAME,
    SCAN_DEPENDENCY_BOUNDS, SCAN_PATTERNS, append_found, critical_findings, found_line,
    numbered_added_lines, report_name_for_scan, report_text, unbounded_dependencies, write_report,
};
use std::fs;

// ── Module constants ────────────────────────────────────────────────────

#[test]
fn max_matches_is_ten() {
    assert_eq!(MAX_MATCHES, 10);
}

#[test]
fn lockfile_excludes_match_upstream() {
    assert_eq!(
        LOCKFILE_EXCLUDES,
        &[":!uv.lock", ":!*.lock", ":!pnpm-lock.yaml", ":!yarn.lock"]
    );
}

#[test]
fn scan_names_and_report_names_match_main() {
    assert_eq!(SCAN_PATTERNS, "patterns");
    assert_eq!(SCAN_DEPENDENCY_BOUNDS, "dependency-bounds");
    assert_eq!(PATTERNS_REPORT_NAME, "supply-chain-findings.md");
    assert_eq!(BOUNDS_REPORT_NAME, "supply-chain-unbounded.txt");
    assert_eq!(report_name_for_scan("patterns"), Some("supply-chain-findings.md"));
    assert_eq!(
        report_name_for_scan("dependency-bounds"),
        Some("supply-chain-unbounded.txt")
    );
    assert_eq!(report_name_for_scan("bogus"), None);
}

#[test]
fn found_line_payload_matches_set_found() {
    assert_eq!(found_line(true), "found=true\n");
    assert_eq!(found_line(false), "found=false\n");
}

#[test]
fn report_text_appends_single_newline() {
    assert_eq!(report_text("body"), "body\n");
}

// ── numbered_added_lines ────────────────────────────────────────────────

#[test]
fn numbers_added_lines_like_grep_n() {
    let diff = "diff --git a/x.py b/x.py\n--- a/x.py\n+++ b/x.py\n@@ -1 +1 @@\n-old\n+new\n";
    let added = numbered_added_lines(diff);
    // `grep -n '^+'` numbers every diff line; the `+++` header is an added
    // line upstream does not filter here (only moved-line pairs consume it,
    // and `---`/`+++` keys differ), so it is numbered too.
    assert!(added.iter().any(|l| l.ends_with(":+++ b/x.py")));
    assert!(added.iter().any(|l| l.ends_with(":+new")));
    assert!(!added.iter().any(|l| l.ends_with(":-old")));
    // Line numbers are 1-based positions in `diff.split("\n")`.
    let numbered: Vec<&str> = added.iter().map(|s| s.as_str()).collect();
    assert!(numbered.contains(&"3:+++ b/x.py"));
    assert!(numbered.contains(&"5:+new"));
}

#[test]
fn moved_line_is_not_judged() {
    let diff = "diff --git a/f.py b/f.py\n--- a/f.py\n+++ b/f.py\n@@\n-x = 1\n+x = 1\n";
    // Same text removed and added under the same filename: moved, excluded.
    assert_eq!(numbered_added_lines(diff).iter().filter(|l| l.ends_with("+x = 1")).count(), 0);
}

#[test]
fn moved_line_consumes_one_removed_per_added() {
    let diff = "diff --git a/f.py b/f.py\n--- a/f.py\n+++ b/f.py\n@@\n-x = 1\n+x = 1\n+x = 1\n";
    // One removal excuses one addition; the second copy is still judged.
    let hits: Vec<String> = numbered_added_lines(diff)
        .into_iter()
        .filter(|l| l.ends_with("+x = 1"))
        .collect();
    assert_eq!(hits.len(), 1);
}

#[test]
fn copy_whose_source_keeps_line_is_judged() {
    // No removal at all: a pure addition is judged even if the same text
    // exists elsewhere untouched.
    let diff = "diff --git a/new.py b/new.py\n--- /dev/null\n+++ b/new.py\n@@\n+x = 1\n";
    assert!(numbered_added_lines(diff).iter().any(|l| l.ends_with("+x = 1")));
}

#[test]
fn same_text_from_another_filename_is_judged() {
    // Removal in a.py, addition in b.py: different file keys, still judged.
    let diff = "diff --git a/a.py b/a.py\n--- a/a.py\n+++ b/a.py\n@@\n-x = 1\ndiff --git a/b.py b/b.py\n--- a/b.py\n+++ b/b.py\n@@\n+x = 1\n";
    assert!(numbered_added_lines(diff).iter().any(|l| l.ends_with("+x = 1")));
}

#[test]
fn filename_tracks_last_diff_git_header() {
    // A moved line only cancels against the same filename: removal in old.py
    // must not excuse the identical addition in new.py.
    let diff = "diff --git a/old.py b/old.py\n--- a/old.py\n+++ b/old.py\n@@\n-x = 1\ndiff --git a/new.py b/new.py\n--- a/new.py\n+++ b/new.py\n@@\n+x = 1\n";
    assert!(numbered_added_lines(diff).iter().any(|l| l.ends_with("+x = 1")));
}

// ── critical_findings ───────────────────────────────────────────────────

const B64_EXEC_LINE: &str = "+payload = base64.b64decode(blob); exec(payload)";
const SUBPROCESS_B64_LINE: &str = "+p = subprocess.Popen(cmd + base64_key)";

fn wrapped_added(line: &str) -> String {
    format!("diff --git a/p.py b/p.py\n--- a/p.py\n+++ b/p.py\n@@ -1 +1 @@\n{line}\n")
}

#[test]
fn empty_diff_has_no_findings() {
    assert_eq!(critical_findings(""), "");
}

#[test]
fn base64_plus_exec_fires_first_indicator() {
    let report = critical_findings(&wrapped_added(B64_EXEC_LINE));
    assert!(report.contains("### 🚨 CRITICAL: base64 decode + exec/eval combo"));
    assert!(report.contains("Base64-decoded strings passed directly to exec/eval"));
    assert!(report.contains("**Matches:**"));
    assert!(report.contains(B64_EXEC_LINE));
}

#[test]
fn base64_alone_does_not_fire() {
    let report = critical_findings(&wrapped_added("+x = base64.b64decode(blob)"));
    assert!(!report.contains("CRITICAL"));
    assert_eq!(report, "");
}

#[test]
fn exec_alone_does_not_fire() {
    let report = critical_findings(&wrapped_added("+exec(payload)"));
    assert_eq!(report, "");
}

#[test]
fn indicator_matching_is_case_insensitive() {
    let report = critical_findings(&wrapped_added("+X = BASE64.B64DECODE(B); EVAL(X)"));
    assert!(report.contains("base64 decode + exec/eval combo"));
}

#[test]
fn all_decode_spellings_fire_with_eval() {
    for call in ["b64decode", "decodebytes", "urlsafe_b64decode"] {
        let line = format!("+x = base64.{call}(b); eval(x)");
        let report = critical_findings(&wrapped_added(&line));
        assert!(report.contains("base64 decode + exec/eval combo"), "missed {call}");
    }
}

#[test]
fn subprocess_with_base64_fires_second_indicator() {
    let report = critical_findings(&wrapped_added(SUBPROCESS_B64_LINE));
    assert!(report.contains("### 🚨 CRITICAL: subprocess with encoded/obfuscated command"));
    assert!(report.contains("hex-encoded are a strong indicator"));
}

#[test]
fn subprocess_alone_does_not_fire() {
    let report = critical_findings(&wrapped_added("+subprocess.run(['ls'])"));
    assert_eq!(report, "");
}

#[test]
fn subprocess_call_and_run_spellings_fire() {
    for call in ["Popen", "call", "run"] {
        let line = format!("+subprocess.{call}(base64_blob)");
        let report = critical_findings(&wrapped_added(&line));
        assert!(report.contains("subprocess with encoded/obfuscated command"), "missed {call}");
    }
}

#[test]
fn subprocess_with_hex_escape_fires() {
    let report = critical_findings(&wrapped_added("+subprocess.run(cmd + \"\\x41\\x42\")"));
    assert!(report.contains("subprocess with encoded/obfuscated command"));
}

#[test]
fn subprocess_with_chr_fires() {
    let report = critical_findings(&wrapped_added("+subprocess.call(chr(65) + chr(66))"));
    assert!(report.contains("subprocess with encoded/obfuscated command"));
}

#[test]
fn moved_payload_line_is_not_a_finding() {
    // Same payload removed and added under the same name: moved, not judged.
    let diff = format!(
        "diff --git a/p.py b/p.py\n--- a/p.py\n+++ b/p.py\n@@\n-{tail}\n+{tail}\n",
        tail = &B64_EXEC_LINE[1..]
    );
    assert_eq!(critical_findings(&diff), "");
}

#[test]
fn matches_cap_at_ten_per_indicator() {
    let mut diff = String::from("diff --git a/p.py b/p.py\n--- a/p.py\n+++ b/p.py\n@@\n");
    for _ in 0..12 {
        diff.push_str(B64_EXEC_LINE);
        diff.push('\n');
    }
    let report = critical_findings(&diff);
    // 12 identical hits collapse: only the numbered lines differ, all 12 are
    // added, but the report keeps the first 10.
    let fence = report.matches("```").count();
    assert_eq!(fence, 2);
    let body = report.split("```").nth(1).unwrap();
    assert_eq!(body.lines().count(), 10);
}

// ── unbounded_dependencies ──────────────────────────────────────────────

fn pyproject_diff(lines: &[&str]) -> String {
    let mut diff = String::from(
        "diff --git a/pyproject.toml b/pyproject.toml\n--- a/pyproject.toml\n+++ b/pyproject.toml\n@@\n",
    );
    for line in lines {
        diff.push_str(line);
        diff.push('\n');
    }
    diff
}

#[test]
fn unbounded_dep_is_collected() {
    let diff = pyproject_diff(&["+\"requests>=2.0\""]);
    assert_eq!(unbounded_dependencies(&diff), vec!["\"requests>=2.0\"".to_string()]);
}

#[test]
fn unbounded_dep_allows_spaces_and_dots() {
    let diff = pyproject_diff(&["+\"my-pkg_2>= 1.0.2\""]);
    assert_eq!(
        unbounded_dependencies(&diff),
        vec!["\"my-pkg_2>= 1.0.2\"".to_string()]
    );
}

#[test]
fn single_char_extras_match_but_multi_char_do_not() {
    // Upstream quirk (kept 1:1): the extras group matches one character only.
    let diff = pyproject_diff(&["+\"a[b]>=2\""]);
    assert_eq!(unbounded_dependencies(&diff), vec!["\"a[b]>=2\"".to_string()]);
    let diff = pyproject_diff(&["+\"pkg[extra]>=1\""]);
    assert_eq!(unbounded_dependencies(&diff), Vec::<String>::new());
}

#[test]
fn bounded_dep_with_ceiling_does_not_match() {
    let diff = pyproject_diff(&["+\"requests>=2.0,<3.0\""]);
    assert_eq!(unbounded_dependencies(&diff), Vec::<String>::new());
}

#[test]
fn pinned_and_compat_specs_do_not_match() {
    for line in ["+\"requests==2.0\"", "+\"requests~=2.0\"", "+\"requests>2.0\""] {
        let diff = pyproject_diff(&[line]);
        assert_eq!(unbounded_dependencies(&diff), Vec::<String>::new(), "fired on {line}");
    }
}

#[test]
fn git_urls_and_comments_never_match() {
    for line in [
        "+\"pkg @ git+https://example.com/pkg@abc123\"",
        "+# \"requests>=2.0\"",
    ] {
        let diff = pyproject_diff(&[line]);
        assert_eq!(unbounded_dependencies(&diff), Vec::<String>::new(), "fired on {line}");
    }
}

#[test]
fn plus_plus_plus_header_is_ignored() {
    let diff = "diff --git a/pyproject.toml b/pyproject.toml\n+++ b/pyproject.toml\n@@\n+\"requests>=2.0\"\n";
    // The `+++` header itself must not contribute a match; the added dep does.
    assert_eq!(unbounded_dependencies(&diff), vec!["\"requests>=2.0\"".to_string()]);
}

#[test]
fn multiple_matches_in_diff_order() {
    let diff = pyproject_diff(&["+\"a>=1.0\"", "+\"b>=2.0\""]);
    assert_eq!(
        unbounded_dependencies(&diff),
        vec!["\"a>=1.0\"".to_string(), "\"b>=2.0\"".to_string()]
    );
}

// ── file helpers (explicit-path equivalents of _set_found/_write_report) ─

#[test]
fn append_found_appends_payload_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out");
    append_found(&path, true).unwrap();
    append_found(&path, false).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "found=true\nfound=false\n");
}

#[test]
fn write_report_writes_body_plus_newline() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_report(dir.path(), "supply-chain-findings.md", "body").unwrap();
    assert_eq!(path, dir.path().join("supply-chain-findings.md"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "body\n");
}
