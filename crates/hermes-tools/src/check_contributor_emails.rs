//! Fail when a commit since the merge base with `origin/main` has an unmapped author email.
//!
//! PARITY: `scripts/ci/check_contributor_emails.py` @ a6d60ed (whole module, 132 LOC).
//! Run by the `Check for unmapped contributor emails` step of
//! `.github/workflows/repo-guards.yml`. An email is mapped if it has a file in
//! `contributors/emails/` (one file per email) or an entry in the frozen legacy
//! `AUTHOR_MAP` in `scripts/releases/authors_legacy.py`. Maintainer, bot and
//! GitHub id+login noreply emails are skipped.
//!
//! Exit codes: 0 = every email mapped (or no new commits), 1 = at least one
//! unmapped email; a missing merge base returns git's exit code.
//!
//! DOCUMENTED DIVERGENCES:
//! - `casefold`: Python `str.casefold()` is approximated by Unicode lowercase
//!   plus `ß` → `ss` folding. Email keys are ASCII in practice; the `ß`/`SS`
//!   pair from the upstream case-collision test is covered.
//! - `publish` / `action_required` (scripts/ci/review_status.py) are not part of
//!   this module. This crate returns the missing list, the `detail` string and
//!   the report text; the CI step publishes them under `ARTIFACT`.
//! - `_git` timeout uses a polling wait plus kill, like
//!   `crate::working_diff`, instead of Python's `timeout=`.
//! - An unreadable `contributors/emails` directory yields no match
//!   (fail-closed to unmapped) instead of raising; a missing legacy map file
//!   yields an empty map, mirroring upstream's `except OSError`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Review-status artifact name (`scripts/ci/review_status.py` artifact).
pub const ARTIFACT: &str = "contributor-check";
/// `GIT_TIMEOUT` (upstream line 28): seconds per git call.
pub const GIT_TIMEOUT_SECS: u64 = 120;
/// `LEGACY_MAP` (upstream line 29): frozen legacy map, read as text.
pub const LEGACY_MAP_REL: &str = "scripts/releases/authors_legacy.py";
/// `contributors/emails` directory, relative to the repo root.
pub const EMAILS_DIR_REL: &str = "contributors/emails";
/// `SKIPPED` (upstream line 30-31): fnmatch patterns that never need a mapping.
pub const SKIPPED: &[&str] = &[
    "*teknium*",
    "*noreply@github.com*",
    "*dependabot*",
    "*github-actions*",
    "*anthropic.com*",
    "*cursor.com*",
];
/// `action_required` source for the contributor check.
pub const ACTION_SOURCE: &str = "contributor attribution";
/// `action_required` title for the contributor check.
pub const ACTION_TITLE: &str = "Unmapped contributor email(s)";
/// `action_required` summary for the contributor check.
pub const ACTION_SUMMARY: &str = "New contributor email(s) are not in AUTHOR_MAP.";
/// Printed when there are no new commits (`main`, upstream line 111).
pub const NO_NEW_COMMITS_MESSAGE: &str = "No new commits to check.";
/// Printed when every email is mapped (upstream line 120).
pub const ALL_MAPPED_MESSAGE: &str = "✅ All contributor emails are mapped.";

/// `HOW_TO_FIX` (upstream lines 35-49), without the leading-line escape.
pub const HOW_TO_FIX: &str = "Run from the PR branch:\n```\npython3 scripts/audit_pr_attribution.py --fix\ngit add contributors && git commit -m \"chore: map contributor emails\" && git push\n```\nOr map one email manually (do NOT edit AUTHOR_MAP in scripts/releases/authors_legacy.py):\n```\npython3 scripts/add_contributor.py <email> <github-username>\n```\nTo find the GitHub username for an email:\n```\ngh api 'search/users?q=EMAIL+in:email' --jq '.items[0].login'\n```\n";

/// Approximate Python `str.casefold()` for email keys: Unicode lowercase plus
/// `ß` → `ss` (Rust's lowercase keeps `ß`; Python folds it to `ss`).
pub fn casefold(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut out = String::with_capacity(lower.len());
    for ch in lower.chars() {
        if ch == 'ß' {
            out.push_str("ss");
        } else {
            out.push(ch);
        }
    }
    out
}

/// Case-sensitive fnmatch (`fnmatch.fnmatchcase`): `*` matches any sequence,
/// `?` matches one character, `[seq]` / `[!seq]` match one character from the
/// class with `-` ranges. An unterminated `[` is a literal.
pub fn fnmatch_case(name: &str, pattern: &str) -> bool {
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    fn inner(n: &[char], p: &[char]) -> bool {
        if p.is_empty() {
            return n.is_empty();
        }
        if p[0] == '*' {
            let mut pi = 0;
            while pi < p.len() && p[pi] == '*' {
                pi += 1;
            }
            let rest = &p[pi..];
            if rest.is_empty() {
                return true;
            }
            for i in 0..=n.len() {
                if inner(&n[i..], rest) {
                    return true;
                }
            }
            return false;
        }
        if n.is_empty() {
            return false;
        }
        if p[0] == '?' {
            return inner(&n[1..], &p[1..]);
        }
        if p[0] == '[' {
            let mut end = None;
            for (i, &c) in p.iter().enumerate().skip(1) {
                if c == ']' {
                    end = Some(i);
                    break;
                }
            }
            let Some(close) = end else {
                return n[0] == '[' && inner(&n[1..], &p[1..]);
            };
            let mut class: &[char] = &p[1..close];
            let mut negate = false;
            if !class.is_empty() && class[0] == '!' {
                negate = true;
                class = &class[1..];
            }
            let mut matched = false;
            let mut i = 0;
            while i < class.len() {
                if i + 2 < class.len() && class[i + 1] == '-' {
                    let lo = class[i];
                    let hi = class[i + 2];
                    if lo <= n[0] && n[0] <= hi {
                        matched = true;
                        break;
                    }
                    i += 3;
                } else if class[i] == n[0] {
                    matched = true;
                    break;
                } else {
                    i += 1;
                }
            }
            if matched == negate {
                return false;
            }
            return inner(&n[1..], &p[close + 1..]);
        }
        if n[0] != p[0] {
            return false;
        }
        inner(&n[1..], &p[1..])
    }
    inner(&n, &p)
}

/// True when any `SKIPPED` fnmatch pattern matches (case-sensitive).
pub fn is_skipped(email: &str) -> bool {
    SKIPPED.iter().any(|pat| fnmatch_case(email, pat))
}

/// True for GitHub id+login noreply addresses: upstream
/// `re.compile(r"\+.*@users\.noreply\.github\.com").search(email)`.
/// Equivalent without a regex engine: a `+` with
/// `@users.noreply.github.com` later in the string.
pub fn is_github_noreply(email: &str) -> bool {
    match email.find('+') {
        Some(plus) => email[plus..].contains("@users.noreply.github.com"),
        None => false,
    }
}

/// Upstream `is_mapped(email, legacy_map)`: skipped and id+login noreply
/// emails pass; otherwise the folded email must match a file (not a directory)
/// directly under `emails_dir`, or appear quoted in the folded legacy map text.
pub fn is_mapped(email: &str, legacy_map_contents: &str, emails_dir: &Path) -> bool {
    if is_skipped(email) {
        return true;
    }
    if is_github_noreply(email) {
        return true;
    }
    let folded = casefold(email);
    if emails_dir.is_dir() {
        if let Ok(entries) = std::fs::read_dir(emails_dir) {
            for entry in entries.flatten() {
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if !ft.is_file() {
                    continue;
                }
                if casefold(&entry.file_name().to_string_lossy()) == folded {
                    return true;
                }
            }
        }
    }
    let needle = format!("\"{folded}\"");
    casefold(legacy_map_contents).contains(&needle)
}

/// Sorted unique author emails from `git log --format=%ae` stdout
/// (`sort -u`); empty output yields no emails, mirroring
/// `"".join(emails)` falsiness.
pub fn parse_author_emails(git_log_stdout: &str) -> Vec<String> {
    let mut emails: Vec<String> = git_log_stdout.lines().map(|s| s.to_string()).collect();
    emails.sort();
    emails.dedup();
    if emails.join("").is_empty() {
        Vec::new()
    } else {
        emails
    }
}

/// Emails in `emails` with no mapping, in input order (input is already
/// `sort -u` order from [`parse_author_emails`]).
pub fn find_unmapped(
    emails: &[String],
    legacy_map_contents: &str,
    emails_dir: &Path,
) -> Vec<String> {
    emails
        .iter()
        .filter(|email| !is_mapped(email, legacy_map_contents, emails_dir))
        .cloned()
        .collect()
}

/// `detail` for `action_required`: one `email (author)` per line.
pub fn format_detail(missing: &[(String, String)]) -> String {
    missing
        .iter()
        .map(|(email, author)| format!("{email} ({author})"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Stdout of upstream `report(missing)`, byte-for-byte in line order.
pub fn format_report(missing: &[(String, String)]) -> String {
    let mut out = String::new();
    out.push('\n');
    out.push_str("⚠️  New contributor email(s) without a mapping:\n");
    out.push('\n');
    for (email, author) in missing {
        out.push_str(&format!("  {email} ({author})\n"));
    }
    out.push('\n');
    out.push_str("Add a mapping file (do NOT edit AUTHOR_MAP in scripts/releases/authors_legacy.py):\n");
    out.push_str("  python3 scripts/audit_pr_attribution.py --fix   # auto-resolve + create files\n");
    out.push_str("or manually:\n");
    for (email, _) in missing {
        out.push_str(&format!("    python3 scripts/add_contributor.py {email} <github-username>\n"));
    }
    out.push('\n');
    out.push_str("To find the GitHub username for an email:\n");
    out.push_str("  gh api 'search/users?q=EMAIL+in:email' --jq '.items[0].login'\n");
    out
}

/// Repo-relative `contributors/emails` directory for `repo_root`.
pub fn default_emails_dir(repo_root: &Path) -> PathBuf {
    repo_root.join(EMAILS_DIR_REL)
}

/// Read the frozen legacy map as lossy text with a UTF-8 BOM stripped
/// (`utf-8-sig`); missing/unreadable files yield an empty map, mirroring
/// upstream's `except OSError`.
pub fn read_legacy_map(repo_root: &Path) -> String {
    match std::fs::read(repo_root.join(LEGACY_MAP_REL)) {
        Err(_) => String::new(),
        Ok(bytes) => {
            let start = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
                3
            } else {
                0
            };
            String::from_utf8_lossy(&bytes[start..]).into_owned()
        }
    }
}

enum GitRunError {
    Timeout,
    Io(std::io::Error),
}

/// Run git with stdin nulled and output captured, killing the child on
/// timeout (equivalent to Python's `timeout=`).
fn run_git(args: &[&str], cwd: &Path, timeout: Duration) -> Result<(i32, String), GitRunError> {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(GitRunError::Io)?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(GitRunError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GitRunError::Io(e));
            }
        }
    };
    let mut stdout = String::new();
    if let Some(mut out) = child.stdout.take() {
        use std::io::Read as _;
        let _ = out.read_to_string(&mut stdout);
    }
    Ok((status.code().unwrap_or(-1), stdout))
}

/// Upstream `new_author_emails()`: sorted unique `%ae` values since the merge
/// base with `origin/main`. `Err(code)` carries git's merge-base exit code
/// (and `-1` for a spawn/timeout failure, which Python would raise).
pub fn new_author_emails_in(repo: &Path) -> Result<Vec<String>, i32> {
    let timeout = Duration::from_secs(GIT_TIMEOUT_SECS);
    let (code, out) = match run_git(&["merge-base", "origin/main", "HEAD"], repo, timeout) {
        Ok(v) => v,
        Err(_) => return Err(-1),
    };
    if code != 0 {
        return Err(code);
    }
    let base = out.trim().to_string();
    if base.is_empty() {
        return Ok(Vec::new());
    }
    let range = format!("{base}..HEAD");
    let args = ["log", range.as_str(), "--format=%ae", "--no-merges"];
    match run_git(&args, repo, timeout) {
        Ok((_, log_out)) => Ok(parse_author_emails(&log_out)),
        Err(_) => Err(-1),
    }
}

/// Upstream `author_name(email)`: `%an` of the newest commit by that author,
/// stripped; empty when git yields nothing (mirrors `check=False`).
pub fn author_name_in(repo: &Path, email: &str) -> String {
    let arg = format!("--author={email}");
    let args = ["log", arg.as_str(), "--format=%an", "-1"];
    match run_git(&args, repo, Duration::from_secs(GIT_TIMEOUT_SECS)) {
        Ok((_, out)) => out.trim().to_string(),
        Err(_) => String::new(),
    }
}
