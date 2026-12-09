//! Scan a PR's added lines for critical supply-chain indicators and unbounded PyPI deps.
//!
//! PARITY: scripts/ci/scan_supply_chain.py @ a6d60ed (146 LOC, ported 1:1).
//!
//! Run by two steps of `.github/workflows/repo-guards.yml` on pull requests,
//! with the PR's base and head commits in `_HERMES_PR_BASE_SHA` and
//! `_HERMES_PR_HEAD_SHA`. Each subcommand appends `found=true|false` to
//! `$GITHUB_OUTPUT` and, on a finding, writes the report that
//! `scripts/ci/review_status.py emit` publishes:
//!
//! ```text
//! python3 scripts/ci/scan_supply_chain.py patterns            # $RUNNER_TEMP/supply-chain-findings.md
//! python3 scripts/ci/scan_supply_chain.py dependency-bounds   # $RUNNER_TEMP/supply-chain-unbounded.txt
//! ```
//!
//! `patterns` is a narrow, high-signal scanner: only critical indicators of
//! supply-chain attacks (the litellm-style payloads). Both diffs run base...head,
//! from the merge base, so only changes this PR introduces are judged.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `re.IGNORECASE` uses full Unicode case folding; Rust `regex` uses
//!   Unicode simple case folding. All patterns and fixtures here are ASCII, so
//!   the two are identical.
//! - `pr_diff` decodes with `surrogateescape` upstream; here invalid UTF-8
//!   becomes U+FFFD via `from_utf8_lossy`. Diffs are UTF-8 in practice.
//! - Upstream `pr_diff` reads `_HERMES_PR_BASE_SHA`/`_HERMES_PR_HEAD_SHA` from
//!   the environment and raises `KeyError` when they are missing. Here the SHAs
//!   are explicit parameters and `pr_diff_from_env` returns an empty diff when
//!   they are missing (same empty-diff outcome as a git failure, which upstream
//!   already maps to `""` via `|| true`).
//! - Upstream enforces a 300s `subprocess` timeout on `git diff`. This library
//!   runs `git diff` without an internal timeout; the CI step timeout covers it.
//! - `_set_found`/`_write_report` read `$GITHUB_OUTPUT`/`$RUNNER_TEMP` from the
//!   environment. Here the paths are explicit parameters (`append_found`,
//!   `write_report`) so the pure report builders stay testable without env.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use regex::{Regex, RegexBuilder};

/// Added-line cap per indicator section in the findings report.
///
/// PARITY: `MAX_MATCHES = 10`.
pub const MAX_MATCHES: usize = 10;

/// Pathspec excludes for the `patterns` diff: lockfiles never carry the
/// judged Python payloads.
///
/// PARITY: `LOCKFILE_EXCLUDES`.
pub const LOCKFILE_EXCLUDES: &[&str] = &[":!uv.lock", ":!*.lock", ":!pnpm-lock.yaml", ":!yarn.lock"];

/// CLI subcommand name for the pattern scanner.
///
/// PARITY: `argparse` choice `"patterns"`.
pub const SCAN_PATTERNS: &str = "patterns";

/// CLI subcommand name for the PyPI upper-bound check.
///
/// PARITY: `argparse` choice `"dependency-bounds"`.
pub const SCAN_DEPENDENCY_BOUNDS: &str = "dependency-bounds";

/// Report filename for the `patterns` scan under `$RUNNER_TEMP`.
///
/// PARITY: `"supply-chain-findings.md"`.
pub const PATTERNS_REPORT_NAME: &str = "supply-chain-findings.md";

/// Report filename for the `dependency-bounds` scan under `$RUNNER_TEMP`.
///
/// PARITY: `"supply-chain-unbounded.txt"`.
pub const BOUNDS_REPORT_NAME: &str = "supply-chain-unbounded.txt";

fn case_insensitive(pattern: &str) -> Regex {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .expect("scan_supply_chain: pattern failed to compile")
}

fn case_sensitive(pattern: &str) -> Regex {
    Regex::new(pattern).expect("scan_supply_chain: pattern failed to compile")
}

struct CompiledIndicator {
    heading: &'static str,
    explanation: &'static str,
    first: Regex,
    second: Regex,
}

struct CompiledPatterns {
    indicators: [CompiledIndicator; 2],
    unbounded_dep: Regex,
}

fn compile_patterns() -> CompiledPatterns {
    CompiledPatterns {
        indicators: [
            CompiledIndicator {
                heading: "### 🚨 CRITICAL: base64 decode + exec/eval combo",
                explanation: "Base64-decoded strings passed directly to exec/eval — the signature of hidden credential-stealing payloads.",
                first: case_insensitive(r"base64\.(b64decode|decodebytes|urlsafe_b64decode)"),
                second: case_insensitive(r"exec\(|eval\("),
            },
            CompiledIndicator {
                heading: "### 🚨 CRITICAL: subprocess with encoded/obfuscated command",
                explanation: "Subprocess calls whose command strings are base64- or hex-encoded are a strong indicator of payload execution.",
                first: case_sensitive(r"subprocess\.(Popen|call|run)\s*\("),
                second: case_insensitive(r"base64|\\x[0-9a-f]{2}|chr\("),
            },
        ],
        // A dep spec with `>=` and no `,<` ceiling (the pattern cannot match
        // one); git+ URLs (commit SHAs) and comments never match.
        // The workflow's ERE spelled the extras group `\[[^\]]*\]`; in a POSIX
        // bracket the backslash is literal, so that is one non-backslash
        // character then `]*`. Kept as is: an extras group matches only when
        // it holds one character (`"a[b]>=2"`, not `"pkg[extra]>=1"`).
        unbounded_dep: case_sensitive(r#""[a-zA-Z0-9_-]+(?:\[[^\\]\]*\])?>=[ 0-9.]+"#),
    }
}

static COMPILED: LazyLock<CompiledPatterns> = LazyLock::new(compile_patterns);

/// Indicator headings in scan order.
///
/// PARITY: `INDICATORS[i].heading`.
pub fn indicator_headings() -> [&'static str; 2] {
    [
        COMPILED.indicators[0].heading,
        COMPILED.indicators[1].heading,
    ]
}

/// `grep -n '^+'` over the diff, less the lines the PR only moved.
///
/// The diff has no rename detection, so a moved file is all removed lines at
/// its old path and all added lines at its new one. An added line is left out
/// when the diff also removes a line with the same text from a file of the
/// same name, once per removed line. A copy whose source keeps the line, a
/// second copy of a moved file, and text taken from a file of another name
/// are still judged.
///
/// PARITY: `numbered_added_lines`.
pub fn numbered_added_lines(diff: &str) -> Vec<String> {
    // First character dropped per line (Python `line[1:]` drops one Unicode
    // scalar, not one byte).
    fn without_first(line: &str) -> &str {
        match line.chars().next() {
            Some(c) => &line[c.len_utf8()..],
            None => "",
        }
    }

    let lines: Vec<&str> = diff.split('\n').collect();
    let mut names: Vec<&str> = Vec::with_capacity(lines.len());
    let mut keys: Vec<(String, String)> = Vec::with_capacity(lines.len());
    let mut name = "";
    for line in &lines {
        if line.starts_with("diff --git ") {
            let after = match line.rsplit_once('/') {
                Some((_, after)) => after,
                None => line,
            };
            name = after.trim_end_matches('"');
        }
        names.push(name);
        keys.push((name.to_string(), without_first(line).to_string()));
    }

    let mut removed: HashMap<(&str, &str), usize> = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with('-') {
            let key = (names[i], keys[i].1.as_str());
            *removed.entry(key).or_insert(0) += 1;
        }
    }

    let mut added = Vec::new();
    for (number, line) in lines.iter().enumerate() {
        if !line.starts_with('+') {
            continue;
        }
        let key = (names[number], keys[number].1.as_str());
        match removed.get_mut(&key) {
            Some(count) if *count > 0 => {
                *count -= 1;
            }
            _ => {
                added.push(format!("{}:{line}", number + 1));
            }
        }
    }
    added
}

/// Scan the PR's added lines for critical supply-chain indicators.
///
/// Returns the markdown report body (empty when clean). Each indicator with at
/// least one hit contributes `\n{heading}\n{explanation}\n\n**Matches:**\n```\n`
/// plus up to `MAX_MATCHES` `number:line` hits, closed with `\n```\n`.
///
/// PARITY: `critical_findings`.
pub fn critical_findings(diff: &str) -> String {
    let added = numbered_added_lines(diff);
    let mut findings = String::new();
    for indicator in &COMPILED.indicators {
        let hits: Vec<&String> = added
            .iter()
            .filter(|line| indicator.first.is_match(line) && indicator.second.is_match(line))
            .collect();
        if !hits.is_empty() {
            let matches = hits
                .iter()
                .take(MAX_MATCHES)
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            findings.push_str(&format!(
                "\n{}\n{}\n\n**Matches:**\n```\n{matches}\n```\n",
                indicator.heading, indicator.explanation
            ));
        }
    }
    findings
}

/// Collect unbounded PyPI dependency specs from added `pyproject.toml` lines.
///
/// An added line is `line.startswith("+") and not line.startswith("+++")`;
/// every `UNBOUNDED_DEP` match on those lines is returned in diff order.
///
/// PARITY: `unbounded_dependencies`.
pub fn unbounded_dependencies(diff: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in diff.split('\n') {
        if !line.starts_with('+') || line.starts_with("+++") {
            continue;
        }
        for m in COMPILED.unbounded_dep.find_iter(line) {
            out.push(m.as_str().to_string());
        }
    }
    out
}

/// Three-dot diff of the PR for the given pathspecs.
///
/// A git failure yields an empty diff, as `|| true` did.
///
/// PARITY: `pr_diff`.
pub fn pr_diff(base_sha: &str, head_sha: &str, pathspecs: &[&str]) -> String {
    let commits = format!("{base_sha}...{head_sha}");
    let mut cmd = Command::new("git");
    cmd.arg("diff")
        .arg("--no-renames")
        .arg(commits)
        .arg("--");
    for spec in pathspecs {
        cmd.arg(spec);
    }
    let output = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    match output {
        Ok(output) => String::from_utf8_lossy(&output.stdout).into_owned(),
        Err(_) => String::new(),
    }
}

/// Three-dot diff of the PR using the CI environment's SHAs.
///
/// Returns an empty diff when `_HERMES_PR_BASE_SHA`/`_HERMES_PR_HEAD_SHA` are
/// missing or git fails. Upstream raises `KeyError` on missing env and maps
/// only git failures to `""`; the empty-diff outcome here matches the
/// git-failure arm verbatim (see module divergences).
pub fn pr_diff_from_env(pathspecs: &[&str]) -> String {
    let base = std::env::var("_HERMES_PR_BASE_SHA").unwrap_or_default();
    let head = std::env::var("_HERMES_PR_HEAD_SHA").unwrap_or_default();
    if base.is_empty() || head.is_empty() {
        return String::new();
    }
    pr_diff(&base, &head, pathspecs)
}

/// Payload line appended to `$GITHUB_OUTPUT` by the scan subcommands.
///
/// PARITY: `_set_found` write payload (`found=true|false` + newline).
pub fn found_line(found: bool) -> String {
    if found {
        "found=true\n".to_string()
    } else {
        "found=false\n".to_string()
    }
}

/// Append the scan outcome to the given `$GITHUB_OUTPUT` file.
///
/// PARITY: `_set_found`.
pub fn append_found(github_output: &Path, found: bool) -> io::Result<()> {
    use std::io::Write as _;
    let mut fh = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(github_output)?;
    fh.write_all(found_line(found).as_bytes())
}

/// Report body with the single trailing newline the CI artifact carries.
///
/// PARITY: `_write_report` writes `text + "\n"`.
pub fn report_text(report: &str) -> String {
    format!("{report}\n")
}

/// Write the scan report under the given `$RUNNER_TEMP` directory.
///
/// PARITY: `_write_report`.
pub fn write_report(runner_temp: &Path, name: &str, text: &str) -> io::Result<PathBuf> {
    let path = runner_temp.join(name);
    std::fs::write(&path, report_text(text))?;
    Ok(path)
}

/// Report filename for a scan subcommand.
///
/// PARITY: `main` branch (`"supply-chain-findings.md"` for `patterns`,
/// `"supply-chain-unbounded.txt"` for `dependency-bounds`).
pub fn report_name_for_scan(scan: &str) -> Option<&'static str> {
    match scan {
        s if s == SCAN_PATTERNS => Some(PATTERNS_REPORT_NAME),
        s if s == SCAN_DEPENDENCY_BOUNDS => Some(BOUNDS_REPORT_NAME),
        _ => None,
    }
}
