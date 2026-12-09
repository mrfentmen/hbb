//! Audit (and auto-fix) contributor email mappings for a PR branch.
//!
//! PARITY: `scripts/audit_pr_attribution.py` @ a6d60ed (whole module, 151 LOC).
//!
//! Mirrors the CI gate in `.github/workflows/repo-guards.yml` (its
//! contributor-email step) so salvage branches never bounce off it. Run from
//! the branch about to be pushed: report-only by default, `--fix` creates
//! `contributors/emails/` mapping files.
//!
//! Logic (kept in sync with that repo-guards.yml step):
//! - scans `git log $(git merge-base origin/main HEAD)..HEAD --format=%ae`
//! - skips teknium/bot emails and `<id>+<login>@users.noreply.github.com`
//!   (CI auto-resolves those)
//! - everything else must have `contributors/emails/<email>` or a legacy
//!   AUTHOR_MAP entry in `scripts/releases/authors_legacy.py`
//!
//! `--fix` resolution order for an unmapped email:
//! 1. bare `<login>@users.noreply.github.com` → `<login>`, verified via
//!    `gh api users/<login>`
//! 2. `gh api 'search/users?q=<email>+in:email'`
//! 3. otherwise the manual `add_contributor.py` command is printed.
//!
//! Documented divergences (module shape, never behavior):
//! - `REPO_ROOT` is an explicit `repo_root: &Path` parameter (no
//!   module-global cwd sniffing); `--fix` parsing lives with the caller,
//!   which passes `fix: bool`.
//! - Python `str.casefold` is `str::to_lowercase` here; identical for the
//!   email addresses this gate handles.
//! - `BARE_NOREPLY_RE` uses a lookahead (`-(?=[A-Za-z0-9])`) the std `regex`
//!   crate cannot compile, so the capture uses
//!   `^([A-Za-z0-9][A-Za-z0-9-]{0,38})@users\.noreply\.github\.com$` plus an
//!   explicit reject of trailing or doubled hyphens — exactly equivalent
//!   (the lookahead accepts a hyphen only when followed by `[A-Za-z0-9]`).
//! - `{author!r}` renders with single quotes (CPython repr for the plain
//!   names this gate prints); backslashes and single quotes are escaped.
//! - a failed `add_contributor.py` invocation lands the email in the manual
//!   block (exit 1 either way) instead of aborting with a traceback.

use std::collections::HashMap;
use std::path::Path;

use once_cell::sync::Lazy;
use regex::Regex;

/// Substring match (case-sensitive, like upstream) excuses an email.
pub const SKIP_SUBSTRINGS: &[&str] = &[
    "teknium",
    "noreply@github.com",
    "dependabot",
    "github-actions",
    "anthropic.com",
    "cursor.com",
];

/// Upstream `ID_NOREPLY_RE`: `<digits>+<anything>@users.noreply.github.com`.
static ID_NOREPLY_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\d+\+.+@users\.noreply\.github\.com$").expect("id noreply re"));

/// Upstream `BARE_NOREPLY_RE` capture shape (hyphen rule enforced in
/// [`bare_noreply_login`]; see module docs).
static BARE_NOREPLY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^([A-Za-z0-9][A-Za-z0-9-]{0,38})@users\.noreply\.github\.com$")
        .expect("bare noreply re")
});

pub const ALL_MAPPED_MESSAGE: &str = "✅ All contributor emails on this branch are mapped.";
pub const REPORT_TAIL_MESSAGE: &str =
    "\nRun with --fix to auto-create mapping files, or manually:";
pub const RESOLVE_FAIL_MESSAGE: &str = "\nCould not auto-resolve; map manually:";
pub const DONE_MESSAGE: &str = "\nDone — remember to `git add contributors && git commit`.";

pub const BARE_HOW: &str = "bare-noreply local part (verified user exists)";
pub const SEARCH_HOW: &str = "GitHub email search";

/// Upstream `any(s in email for s in SKIP_SUBSTRINGS)`.
pub fn is_skipped(email: &str) -> bool {
    SKIP_SUBSTRINGS.iter().any(|s| email.contains(s))
}

/// Upstream `ID_NOREPLY_RE.search(email)`.
pub fn is_id_noreply(email: &str) -> bool {
    ID_NOREPLY_RE.is_match(email)
}

/// Upstream `BARE_NOREPLY_RE.match(email)` login group, if it matches.
pub fn bare_noreply_login(email: &str) -> Option<String> {
    let login = BARE_NOREPLY_RE
        .captures(email)?
        .get(1)?
        .as_str()
        .to_string();
    // Lookahead equivalence: a hyphen must be followed by `[A-Za-z0-9]`,
    // so trailing or doubled hyphens never match upstream.
    if login.ends_with('-') || login.contains("--") {
        return None;
    }
    Some(login)
}

/// Upstream `is_mapped(email)`: skip substrings, `ID+login` noreply,
/// a `contributors/emails/<email>` file (case-insensitive), or a quoted
/// legacy entry in `scripts/releases/authors_legacy.py` (case-insensitive).
pub fn is_mapped(repo_root: &Path, email: &str) -> bool {
    if is_skipped(email) {
        return true;
    }
    if is_id_noreply(email) {
        return true;
    }
    // Case-insensitive: the directory cannot hold two case variants of one email.
    let folded = email.to_lowercase();
    let emails_dir = repo_root.join("contributors").join("emails");
    let dir_hit = emails_dir.is_dir()
        && std::fs::read_dir(&emails_dir)
            .map(|entries| {
                entries.flatten().any(|entry| {
                    entry.path().is_file()
                        && entry.file_name().to_string_lossy().to_lowercase() == folded
                })
            })
            .unwrap_or(false);
    if dir_hit {
        return true;
    }
    let authors_py = repo_root
        .join("scripts")
        .join("releases")
        .join("authors_legacy.py");
    if let Ok(bytes) = std::fs::read(&authors_py) {
        // Upstream reads utf-8-sig (BOM-tolerant) with errors replaced.
        let text = String::from_utf8_lossy(strip_utf8_bom(&bytes)).to_lowercase();
        if text.contains(&format!("\"{folded}\"")) {
            return true;
        }
    }
    false
}

fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

/// Upstream `new_emails()` parsing step: trimmed, non-empty, sorted, deduped.
pub fn parse_new_emails(log_output: &str) -> Vec<String> {
    let mut emails: Vec<String> = log_output
        .lines()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_string)
        .collect();
    emails.sort();
    emails.dedup();
    emails
}

/// Upstream `[e for e in new_emails() if not is_mapped(e)]` filter step.
pub fn find_unmapped(repo_root: &Path, emails: &[String]) -> Vec<String> {
    emails
        .iter()
        .filter(|e| !is_mapped(repo_root, e))
        .cloned()
        .collect()
}

fn spawn_command(repo_root: &Path, args: &[&str]) -> (bool, String, String) {
    let mut cmd = std::process::Command::new(args[0]);
    if args.len() > 1 {
        cmd.args(&args[1..]);
    }
    let output = match cmd.current_dir(repo_root).output() {
        Ok(output) => output,
        Err(err) => return (false, String::new(), err.to_string()),
    };
    // Upstream decodes with errors="replace" and strips the stdout.
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    (output.status.success(), stdout, stderr)
}

/// Upstream `run(*args, check=True)`: trimmed stdout, or
/// `"<argv>: <stderr>"` on failure.
pub fn run_command(repo_root: &Path, args: &[&str]) -> Result<String, String> {
    let (ok, stdout, stderr) = spawn_command(repo_root, args);
    if ok {
        Ok(stdout)
    } else {
        Err(format!("{}: {}", args.join(" "), stderr))
    }
}

/// Upstream `run(*args, check=False)`: trimmed stdout whatever the status.
pub fn run_command_no_check(repo_root: &Path, args: &[&str]) -> String {
    spawn_command(repo_root, args).1
}

/// Upstream `new_emails()`: merge-base against `origin/main`, then
/// `--format=%ae` log authors on the branch range.
pub fn new_emails(repo_root: &Path) -> Result<Vec<String>, String> {
    let base = run_command(repo_root, &["git", "merge-base", "origin/main", "HEAD"])?;
    let range = format!("{base}..HEAD");
    let log = run_command_no_check(
        repo_root,
        &["git", "log", range.as_str(), "--format=%ae", "--no-merges"],
    );
    Ok(parse_new_emails(&log))
}

/// Upstream `run("git", "log", f"--author={email}", "--format=%an", "-1")`.
pub fn author_for_email(repo_root: &Path, email: &str) -> String {
    let flag = format!("--author={email}");
    run_command_no_check(
        repo_root,
        &["git", "log", flag.as_str(), "--format=%an", "-1"],
    )
}

/// Upstream `gh_json(*args)`: `gh api …` stdout parsed as JSON, `None`
/// when empty, unparsable, or the helper is missing/failing.
pub fn gh_json(repo_root: &Path, api_args: &[&str]) -> Option<serde_json::Value> {
    let mut full = vec!["gh", "api"];
    full.extend(api_args.iter().copied());
    let (_, stdout, _) = spawn_command(repo_root, &full);
    if stdout.is_empty() {
        return None;
    }
    serde_json::from_str(&stdout).ok()
}

fn user_login_value(user: &serde_json::Value) -> Option<String> {
    let login = user.get("login")?.as_str()?;
    if login.is_empty() {
        return None;
    }
    Some(login.to_string())
}

fn search_login_value(found: &serde_json::Value) -> Option<String> {
    let login = found
        .get("items")?
        .as_array()?
        .first()?
        .get("login")?
        .as_str()?;
    if login.is_empty() {
        return None;
    }
    Some(login.to_string())
}

/// Upstream `gh api users/<login>` response login, if present and non-empty.
pub fn parse_gh_user_login(json_text: &str) -> Option<String> {
    user_login_value(&serde_json::from_str(json_text).ok()?)
}

/// Upstream `gh api search/users?...` first-hit login, if present.
pub fn parse_gh_search_login(json_text: &str) -> Option<String> {
    search_login_value(&serde_json::from_str(json_text).ok()?)
}

/// Pure core of upstream `resolve_login(email)`: bare-noreply verification
/// first, then GitHub email search. Returns `(login, how)`.
pub fn resolve_login_from_parts(
    email: &str,
    user: Option<&serde_json::Value>,
    search: Option<&serde_json::Value>,
) -> Option<(String, String)> {
    if bare_noreply_login(email).is_some() {
        if let Some(user) = user {
            if let Some(login) = user_login_value(user) {
                return Some((login, BARE_HOW.to_string()));
            }
        }
    }
    if let Some(found) = search {
        if let Some(login) = search_login_value(found) {
            return Some((login, SEARCH_HOW.to_string()));
        }
    }
    None
}

/// Upstream `resolve_login(email)`: `gh api users/<login>` for a bare
/// noreply local part, then `gh api search/users?q=<email>+in:email`.
pub fn resolve_login(repo_root: &Path, email: &str) -> Option<(String, String)> {
    let user = bare_noreply_login(email).and_then(|login| {
        let arg = format!("users/{login}");
        gh_json(repo_root, &[arg.as_str()])
    });
    let search_arg = format!("search/users?q={email}+in:email");
    let search = gh_json(repo_root, &[search_arg.as_str()]);
    resolve_login_from_parts(email, user.as_ref(), search.as_ref())
}

/// Upstream `run("python3", "scripts/add_contributor.py", email, login)`.
pub fn create_mapping(repo_root: &Path, email: &str, login: &str) -> Result<String, String> {
    run_command(
        repo_root,
        &["python3", "scripts/add_contributor.py", email, login],
    )
}

/// Upstream `f"⚠️  unmapped: {email} ({author})"` (two spaces).
pub fn unmapped_line(email: &str, author: &str) -> String {
    format!("⚠️  unmapped: {email} ({author})")
}

/// Upstream `f"✔ mapped {email} -> {login}  [{how}]"` (two spaces).
pub fn mapped_line(email: &str, login: &str, how: &str) -> String {
    format!("✔ mapped {email} -> {login}  [{how}]")
}

/// Upstream bare-local-part warning; `{author!r}` renders single-quoted.
pub fn bare_login_warning(login: &str, author: &str) -> String {
    format!(
        "  ⚠ local part is user-controlled — confirm @{login} really is the contributor (git name: {}) before pushing.",
        python_repr(author)
    )
}

fn python_repr(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// Upstream `f"    python3 scripts/add_contributor.py {email} <github-username>"`.
pub fn manual_mapping_line(email: &str) -> String {
    format!("    python3 scripts/add_contributor.py {email} <github-username>")
}

/// Same, with the `  # {author}` suffix used in the `--fix` failure block.
pub fn manual_mapping_line_with_author(email: &str, author: &str) -> String {
    format!("    python3 scripts/add_contributor.py {email} <github-username>  # {author}")
}

/// Pure rendering core of upstream `main()`: `(exit_code, stdout_lines)`
/// for already-attributed `unmapped` pairs. In `--fix` mode `resolved`
/// maps each auto-resolved email to `(login, how)`; absent entries fail.
pub fn render_report(
    unmapped: &[(String, String)],
    fix: bool,
    resolved: &HashMap<String, (String, String)>,
) -> (i32, Vec<String>) {
    if unmapped.is_empty() {
        return (0, vec![ALL_MAPPED_MESSAGE.to_string()]);
    }
    if !fix {
        let mut lines = Vec::with_capacity(unmapped.len() * 2 + 1);
        for (email, author) in unmapped {
            lines.push(unmapped_line(email, author));
        }
        lines.push(REPORT_TAIL_MESSAGE.to_string());
        for (email, _) in unmapped {
            lines.push(manual_mapping_line(email));
        }
        return (1, lines);
    }
    let mut lines = Vec::new();
    let mut failed: Vec<&(String, String)> = Vec::new();
    for pair in unmapped {
        match resolved.get(&pair.0) {
            Some((login, how)) => {
                lines.push(mapped_line(&pair.0, login, how));
                if bare_noreply_login(&pair.0).is_some() {
                    lines.push(bare_login_warning(login, &pair.1));
                }
            }
            None => failed.push(pair),
        }
    }
    if !failed.is_empty() {
        lines.push(RESOLVE_FAIL_MESSAGE.to_string());
        for (email, author) in failed {
            lines.push(manual_mapping_line_with_author(email, author));
        }
        return (1, lines);
    }
    lines.push(DONE_MESSAGE.to_string());
    (0, lines)
}

/// Upstream `main()` wiring: attribute the branch, optionally `--fix`,
/// print the report, return the process exit code.
pub fn audit(repo_root: &Path, fix: bool) -> i32 {
    let emails = match new_emails(repo_root) {
        Ok(emails) => emails,
        Err(err) => {
            eprintln!("audit_pr_attribution: {err}");
            return 1;
        }
    };
    let unmapped: Vec<(String, String)> = find_unmapped(repo_root, &emails)
        .into_iter()
        .map(|email| {
            let author = author_for_email(repo_root, &email);
            (email, author)
        })
        .collect();
    let mut resolved: HashMap<String, (String, String)> = HashMap::new();
    if fix {
        for (email, _) in &unmapped {
            if let Some((login, how)) = resolve_login(repo_root, email) {
                match create_mapping(repo_root, email, &login) {
                    Ok(_) => {
                        resolved.insert(email.clone(), (login, how));
                    }
                    Err(err) => {
                        // Upstream aborts with a traceback here; the email
                        // stays unresolved so the manual block (exit 1 either
                        // way) names the exact command to run instead.
                        eprintln!("audit_pr_attribution: mapping {email} failed: {err}");
                    }
                }
            }
        }
    }
    let (code, lines) = render_report(&unmapped, fix, &resolved);
    for line in &lines {
        println!("{line}");
    }
    code
}
