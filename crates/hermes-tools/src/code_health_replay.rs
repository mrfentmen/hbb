//! Ratchet replay over recently merged PRs: what would the ratchet have blocked?
//!
//! PARITY: `scripts/code_health/replay.py` @ `a6d60ed` (152 LOC, ported 1:1
//! for the orchestration surface).
//!
//! The sample is every PR merged into main inside a closed date window, in
//! PR-number order, so the same window always selects the same PRs. Each run
//! writes `<out>/manifest.json` (number, base, head per PR); `--manifest`
//! replays exactly those ranges, e.g. to compare two engine versions on
//! identical input. It writes `<out>/replay.jsonl` (one row per PR) and
//! prints per-rule totals plus how many measured PRs had at least one
//! blocking finding; a PR whose range cannot be resolved or measured is
//! listed and fails the run.
//!
//! DOCUMENTED DIVERGENCES (same names as in sibling lane docs):
//! - `Measurer`, `compare`, `apply_allows`, and the `gitio` read helpers
//!   (`changed_files`, `known_env_names`, `first_party_names`,
//!   `module_moves`) belong to sibling lanes (measure/compare/gitio ports)
//!   and are driven through [`ReplayBackend`]. There is no default backend:
//!   returning canned findings would be mock code, so the seam stays a
//!   trait the caller implements once those lanes land.
//! - `manifest.json` bytes match `json.dumps(manifest, indent=1)` exactly
//!   (1-space indent, `": "` separators, ASCII-escaped strings); each
//!   `replay.jsonl` row matches `json.dumps` defaults (`", "`/`": "`
//!   separators, ASCII-escaped strings). The writers below are manual so no
//!   new dependency is needed for one-space indents.
//! - Subprocess calls keep upstream's argv/stdin shape (`gh api graphql`,
//!   `git log --first-parent`, `git rev-parse --verify`); the 120 s caps
//!   are enforced by a polling wait that kills the child, and `gh`/`git`
//!   failures surface as `Err(String)` where upstream raises.
//! - `in_scope` mirrors `config.in_scope` (including `PY_EXCLUDE` /
//!   `TS_EXCLUDE`); the `original_path` compat mapping is the identity
//!   until the compat lane lands.
//! - A search page whose `pageInfo` claims another page but names no
//!   cursor stops instead of re-requesting the first page forever.
//! - `pr_range` stops the prefix scan on a malformed log line where
//!   upstream would raise; the range still resolves and the run records it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// The exact GraphQL query upstream sends (`_QUERY`).
pub const GRAPHQL_SEARCH_QUERY: &str = r#"
query($q: String!, $after: String) {
  search(query: $q, type: ISSUE, first: 50, after: $after) {
    pageInfo { hasNextPage endCursor }
    nodes { ... on PullRequest {
      number title mergedAt
      mergeCommit { oid }
      commits(last: 100) { totalCount nodes { commit { messageHeadline } } }
    } }
  }
}"#;

/// Default `--limit` (upstream `argparse` default: 300).
pub const DEFAULT_LIMIT: usize = 300;

/// Timeout for every `gh`/`git` call (upstream `timeout=120`).
pub const COMMAND_TIMEOUT_SECS: u64 = 120;

/// `q` for the issue search: merged PRs to main inside `window`, oldest first.
pub fn search_query(window: &str) -> String {
    format!(
        "repo:NousResearch/hermes-agent is:pr is:merged base:main merged:{window} sort:created-asc"
    )
}

/// Exact `gh` argv for one search page (upstream `merged_prs` arg building).
pub fn gh_search_argv(query: &str, after: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "gh".to_string(),
        "api".to_string(),
        "graphql".to_string(),
        "-f".to_string(),
        format!("query={GRAPHQL_SEARCH_QUERY}"),
        "-f".to_string(),
        format!("q={query}"),
    ];
    if let Some(cursor) = after {
        args.push("-f".to_string());
        args.push(format!("after={cursor}"));
    }
    args
}

/// One merged PR as the search returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhPrNode {
    pub number: i64,
    pub title: String,
    /// `mergeCommit.oid`; nodes without one are dropped (upstream filters
    /// falsy `mergeCommit`, then requires `oid`).
    pub merge_oid: String,
    pub total_commits: i64,
    pub headlines: Vec<String>,
}

/// One parsed search page: the mergeable PRs plus the cursor state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPage {
    pub prs: Vec<GhPrNode>,
    pub has_next: bool,
    pub end_cursor: Option<String>,
}

fn node_text(node: &Value, key: &str) -> Option<String> {
    node.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// Parse one `gh api graphql` response body. Nodes without a
/// `mergeCommit.oid` are dropped; a missing `data.search` or `nodes` array
/// is an error (upstream would raise on the same shape).
pub fn parse_search_page(text: &str) -> Result<SearchPage, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|err| format!("invalid search response: {err}"))?;
    let search = value
        .get("data")
        .and_then(|data| data.get("search"))
        .ok_or_else(|| "invalid search response: missing data.search".to_string())?;
    let nodes = search
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalid search response: missing nodes".to_string())?;
    let mut prs = Vec::new();
    for node in nodes {
        let Some(merge_oid) = node
            .get("mergeCommit")
            .and_then(|commit| commit.get("oid"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let (Some(number), Some(title), Some(total_commits)) = (
            node.get("number").and_then(Value::as_i64),
            node_text(node, "title"),
            node
                .get("commits")
                .and_then(|commits| commits.get("totalCount"))
                .and_then(Value::as_i64),
        ) else {
            continue;
        };
        let headlines = node
            .get("commits")
            .and_then(|commits| commits.get("nodes"))
            .and_then(Value::as_array)
            .map(|commit_nodes| {
                commit_nodes
                    .iter()
                    .filter_map(|entry| {
                        entry
                            .get("commit")
                            .and_then(|commit| commit.get("messageHeadline"))
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        prs.push(GhPrNode {
            number,
            title,
            merge_oid: merge_oid.to_string(),
            total_commits,
            headlines,
        });
    }
    let page_info = search.get("pageInfo");
    Ok(SearchPage {
        prs,
        has_next: page_info
            .and_then(|info| info.get("hasNextPage"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        end_cursor: page_info
            .and_then(|info| info.get("endCursor"))
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// PR-number order, truncated to `limit` (upstream `sorted(...)[:limit]`).
pub fn sort_and_truncate(mut prs: Vec<GhPrNode>, limit: usize) -> Vec<GhPrNode> {
    prs.sort_by_key(|pr| pr.number);
    prs.truncate(limit);
    prs
}

/// Run `program` with `args` in `cwd`, stdin null, output captured, killed
/// after `timeout_secs`. `Ok` is stdout on exit 0 with UTF-8 errors replaced
/// (upstream `errors="replace"`); `Err` carries the start/timeout/exit
/// reason plus trimmed stderr.
fn run_capture(
    program: &str,
    args: &[String],
    cwd: &Path,
    timeout_secs: u64,
) -> Result<String, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .spawn()
        .map_err(|err| format!("{program} failed to start: {err}"))?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    // Drain both pipes on threads so large output cannot deadlock the wait.
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stdout {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let status = loop {
        match child
            .try_wait()
            .map_err(|err| format!("{program} wait failed: {err}"))?
        {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} timed out after {timeout_secs}s"));
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let out_bytes = out_handle.join().unwrap_or_default();
    let err_bytes = err_handle.join().unwrap_or_default();
    if !status.success() {
        let detail: String = String::from_utf8_lossy(&err_bytes)
            .trim()
            .chars()
            .take(2000)
            .collect();
        return Err(format!("{program} failed: {detail}"));
    }
    Ok(String::from_utf8_lossy(&out_bytes).into_owned())
}

/// One `gh api graphql` search page (upstream `merged_prs` inner call).
pub fn run_gh_search_page(
    repo: &Path,
    query: &str,
    after: Option<&str>,
) -> Result<String, String> {
    let argv = gh_search_argv(query, after);
    run_capture(&argv[0], &argv[1..], repo, COMMAND_TIMEOUT_SECS)
}

/// Every merged PR in `window`, in PR-number order, truncated to `limit`
/// (upstream `merged_prs`).
pub fn fetch_merged_prs(
    repo: &Path,
    window: &str,
    limit: usize,
) -> Result<Vec<GhPrNode>, String> {
    let query = search_query(window);
    let mut prs = Vec::new();
    let mut after: Option<String> = None;
    while prs.len() < limit {
        let body = run_gh_search_page(repo, &query, after.as_deref())?;
        let page = parse_search_page(&body)?;
        prs.extend(page.prs);
        if !page.has_next {
            break;
        }
        // No cursor with more pages would re-request page one forever.
        let Some(cursor) = page.end_cursor else {
            break;
        };
        after = Some(cursor);
    }
    Ok(sort_and_truncate(prs, limit))
}

/// `git rev-parse --show-toplevel` (upstream `gitio.repo_root`).
pub fn repo_root(start: &Path) -> Result<PathBuf, String> {
    let out = run_capture(
        "git",
        &["rev-parse".to_string(), "--show-toplevel".to_string()],
        start,
        COMMAND_TIMEOUT_SECS,
    )?;
    Ok(PathBuf::from(out.trim()))
}

/// `git rev-parse --verify <rev>^{commit}` (upstream `gitio.resolve_rev`).
pub fn resolve_rev(repo: &Path, rev: &str) -> Result<String, String> {
    let out = run_capture(
        "git",
        &[
            "rev-parse".to_string(),
            "--verify".to_string(),
            format!("{rev}^{{commit}}"),
        ],
        repo,
        COMMAND_TIMEOUT_SECS,
    )?;
    Ok(out.trim().to_string())
}

/// Raw `git log --first-parent` lines for a merge head (upstream `pr_range`
/// log read): `%H%x00%s`, newest first, `total_commits + 1` rows.
pub fn git_first_parent_log(
    repo: &Path,
    head: &str,
    total_commits: i64,
) -> Result<Vec<String>, String> {
    let out = run_capture(
        "git",
        &[
            "log".to_string(),
            "--first-parent".to_string(),
            "--format=%H%x00%s".to_string(),
            "-n".to_string(),
            (total_commits + 1).to_string(),
            head.to_string(),
        ],
        repo,
        COMMAND_TIMEOUT_SECS,
    )?;
    Ok(out.lines().map(str::to_string).collect())
}

/// How many leading first-parent log rows are the PR's own commits
/// (upstream `pr_range` prefix loop): `%H%x00%s` rows, stopping at the
/// first row outside the PR's subjects. The count `k` gives
/// `base = head~k`.
pub fn rebase_prefix_len(subjects: &HashSet<String>, log_lines: &[String]) -> usize {
    let mut k = 0;
    for line in log_lines {
        let Some((_, subject)) = line.split_once('\0') else {
            break;
        };
        if !subjects.contains(subject) {
            break;
        }
        k += 1;
    }
    k
}

/// The base revision for a rebase-merged PR (upstream `head~max(k, 1)`).
pub fn head_rev_arg(head: &str, prefix_len: usize) -> String {
    format!("{head}~{}", prefix_len.max(1))
}

/// Base/head revisions for a rebase-merged PR: the first-parent prefix of
/// its own commit subjects, else the merge commit's parent
/// (upstream `pr_range`).
pub fn pr_range(repo: &Path, pr: &GhPrNode) -> Result<(String, String), String> {
    let head = pr.merge_oid.clone();
    let subjects: HashSet<String> = pr.headlines.iter().cloned().collect();
    let log = git_first_parent_log(repo, &head, pr.total_commits)?;
    // A row without the %x00 separator ends the scan (see module docs).
    let k = rebase_prefix_len(&subjects, &log);
    let base = resolve_rev(repo, &head_rev_arg(&head, k))?;
    Ok((base, head))
}

/// One replay sample row: number, title, and the base/head range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestRow {
    pub number: i64,
    pub title: String,
    pub base: String,
    pub head: String,
}

impl ManifestRow {
    fn from_json_value(value: &Value) -> Result<Self, String> {
        let number = value
            .get("number")
            .and_then(Value::as_i64)
            .ok_or_else(|| "missing number".to_string())?;
        let title = value
            .get("title")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing title".to_string())?
            .to_string();
        let base = value
            .get("base")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing base".to_string())?
            .to_string();
        let head = value
            .get("head")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing head".to_string())?
            .to_string();
        Ok(Self {
            number,
            title,
            base,
            head,
        })
    }
}

/// Build one manifest row: a resolved range, or `base = ""` with the error
/// in `head` (upstream `build_manifest` `except RuntimeError`).
pub fn manifest_row_from_range(
    number: i64,
    title: &str,
    ranged: Result<(String, String), String>,
) -> ManifestRow {
    match ranged {
        Ok((base, head)) => ManifestRow {
            number,
            title: title.to_string(),
            base,
            head,
        },
        Err(exc) => ManifestRow {
            number,
            title: title.to_string(),
            base: String::new(),
            head: format!("error: {exc}"),
        },
    }
}

/// The sample manifest for `window` (upstream `build_manifest`).
pub fn build_manifest(
    repo: &Path,
    window: &str,
    limit: usize,
) -> Result<Vec<ManifestRow>, String> {
    let prs = fetch_merged_prs(repo, window, limit)?;
    Ok(prs
        .iter()
        .map(|pr| manifest_row_from_range(pr.number, &pr.title, pr_range(repo, pr)))
        .collect())
}

/// Escape a string exactly like `json.dumps` with `ensure_ascii`
/// (lowercase `\uXXXX`, astral planes as surrogate pairs).
fn escape_ascii_json(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            // Printable ASCII passes through; DEL and every other
            // non-ASCII char become \uXXXX like CPython's ESCAPE_ASCII.
            c if (c as u32) >= 0x20 && (c as u32) < 0x7f => out.push(c),
            c => {
                let n = c as u32;
                if n <= 0xffff {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    let v = n - 0x10000;
                    let (hi, lo) = (0xd800 + (v >> 10), 0xdc00 + (v & 0x3ff));
                    out.push_str(&format!("\\u{hi:04x}\\u{lo:04x}"));
                }
            }
        }
    }
}

fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    escape_ascii_json(text, &mut out);
    out.push('"');
    out
}

/// `manifest.json` bytes: exactly `json.dumps(manifest, indent=1) + "\n"`.
pub fn manifest_json(rows: &[ManifestRow]) -> String {
    if rows.is_empty() {
        return "[]\n".to_string();
    }
    let mut out = "[\n".to_string();
    for (index, row) in rows.iter().enumerate() {
        out.push_str(" {\n");
        out.push_str(&format!("  \"number\": {},\n", row.number));
        out.push_str(&format!("  \"title\": {},\n", quoted(&row.title)));
        out.push_str(&format!("  \"base\": {},\n", quoted(&row.base)));
        out.push_str(&format!("  \"head\": {}\n", quoted(&row.head)));
        out.push_str(if index + 1 == rows.len() { " }\n" } else { " },\n" });
    }
    out.push_str("]\n");
    out
}

/// Read a `manifest.json` written by an earlier run (upstream `--manifest`;
/// `utf-8-sig` so a BOM is stripped).
pub fn parse_manifest(text: &str) -> Result<Vec<ManifestRow>, String> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let value: Value =
        serde_json::from_str(text).map_err(|err| format!("invalid manifest: {err}"))?;
    let rows = value
        .as_array()
        .ok_or_else(|| "invalid manifest: expected an array".to_string())?;
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            ManifestRow::from_json_value(row)
                .map_err(|err| format!("invalid manifest row {index}: {err}"))
        })
        .collect()
}

/// `fnmatch` for the `*_EXCLUDE` tables below: `*` spans separators, `?`
/// takes one char, everything else is literal.
fn glob_match(pattern: &str, path: &str) -> bool {
    fn go(pat: &[u8], text: &[u8]) -> bool {
        if pat.is_empty() {
            return text.is_empty();
        }
        if pat[0] == b'*' {
            // Collapse runs of `*`, then try every split point.
            let mut rest = &pat[1..];
            while rest.first() == Some(&b'*') {
                rest = &rest[1..];
            }
            if rest.is_empty() {
                return true;
            }
            // Split points stay on char boundaries so non-ASCII paths
            // cannot panic the slice.
            let mut splits: Vec<usize> =
                text.char_indices().map(|(index, _)| index).collect();
            splits.push(text.len());
            for split in splits {
                if go(rest, &text[split..]) {
                    return true;
                }
            }
            return false;
        }
        if text.is_empty() {
            return false;
        }
        if pat[0] == b'?' || pat[0] == text[0] {
            return go(&pat[1..], &text[1..]);
        }
        false
    }
    go(pattern.as_bytes(), path.as_bytes())
}

fn matches_any(path: &str, globs: &[&str]) -> bool {
    globs.iter().any(|glob| glob_match(glob, path))
}

/// Language of a tracked path the engine measures, or `None`
/// (upstream `config.in_scope`).
pub fn in_scope(path: &str) -> Option<&'static str> {
    const PY_EXCLUDE: &[&str] = &["website/*", "*/node_modules/*", "node_modules/*"];
    const TS_EXCLUDE: &[&str] = &[
        "website/*",
        "*/node_modules/*",
        "node_modules/*",
        "*.d.ts",
        "*/dist/*",
        "*/build/*",
        "*/generated/*",
        "*.generated.ts",
    ];
    if path.ends_with(".py") {
        return if matches_any(path, PY_EXCLUDE) {
            None
        } else {
            Some("py")
        };
    }
    if path.ends_with(".ts")
        || path.ends_with(".tsx")
        || path.ends_with(".mts")
        || path.ends_with(".cts")
    {
        return if matches_any(path, TS_EXCLUDE) {
            None
        } else {
            Some("ts")
        };
    }
    None
}

/// File change between base and head (upstream `gitio.Change`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub status: ChangeStatus,
    pub old: Option<String>,
    pub new: Option<String>,
}

/// Upstream single-letter status codes (`A`, `M`, `D`, `R`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
}

impl ChangeStatus {
    pub fn from_char(code: char) -> Option<Self> {
        match code {
            'A' => Some(Self::Added),
            'M' => Some(Self::Modified),
            'D' => Some(Self::Deleted),
            'R' => Some(Self::Renamed),
            _ => None,
        }
    }

    pub fn as_char(self) -> char {
        match self {
            Self::Added => 'A',
            Self::Modified => 'M',
            Self::Deleted => 'D',
            Self::Renamed => 'R',
        }
    }
}

/// In-scope head/base path sets, each sorted and deduplicated
/// (upstream `replay_one` path filtering).
pub fn split_head_base_paths(changes: &[Change]) -> (Vec<String>, Vec<String>) {
    let mut head = BTreeSet::new();
    let mut base = BTreeSet::new();
    for change in changes {
        if let Some(new) = change.new.as_deref() {
            if in_scope(new).is_some() {
                head.insert(new.to_string());
            }
        }
        if let Some(old) = change.old.as_deref() {
            if in_scope(old).is_some() {
                base.insert(old.to_string());
            }
        }
    }
    (head.into_iter().collect(), base.into_iter().collect())
}

/// One ratchet finding (upstream `model.Finding` fields, in order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayFinding {
    pub path: String,
    pub rule: String,
    pub scope: String,
    pub line: i64,
    pub detail: String,
    pub blocking: bool,
    pub allowed_reason: Option<String>,
}

/// Keep only findings no allow comment waived
/// (upstream `if f.allowed_reason is None`).
pub fn keep_unallowed(findings: Vec<ReplayFinding>) -> Vec<ReplayFinding> {
    findings
        .into_iter()
        .filter(|finding| finding.allowed_reason.is_none())
        .collect()
}

/// The measure/compare seam (upstream `Measurer` + `gitio` + `compare` +
/// `report.apply_allows`): implemented by the caller once the sibling lanes
/// land. Measure maps stay opaque associated types so this module never
/// invents their shapes.
pub trait ReplayBackend {
    type BaseMap;
    type HeadMap;

    fn changed_files(&self, base: &str, head: &str) -> Result<Vec<Change>, String>;
    fn known_env_names(&self, rev: &str) -> Result<HashSet<String>, String>;
    fn first_party_names(&self, rev: &str) -> Result<HashSet<String>, String>;
    fn module_moves(
        &self,
        head: &str,
        changes: &[Change],
    ) -> Result<HashMap<String, String>, String>;
    fn set_measure_context(&mut self, known_env: HashSet<String>, first_party: HashSet<String>);
    fn measure_base(&self, rev: &str, paths: &[String]) -> Result<Self::BaseMap, String>;
    fn measure_head(&self, rev: &str, paths: &[String]) -> Result<Self::HeadMap, String>;
    fn compare(
        &self,
        base: &Self::BaseMap,
        head: &Self::HeadMap,
        changes: &[Change],
        moves: &HashMap<String, String>,
    ) -> Vec<ReplayFinding>;
    fn apply_allows(&self, findings: &mut [ReplayFinding], head: &Self::HeadMap);
}

/// Measure one base/head range and return its unallowed findings
/// (upstream `replay_one`).
pub fn replay_one<B: ReplayBackend>(
    backend: &mut B,
    base: &str,
    head: &str,
) -> Result<Vec<ReplayFinding>, String> {
    let changes = backend.changed_files(base, head)?;
    let (head_paths, base_paths) = split_head_base_paths(&changes);
    if head_paths.is_empty() {
        return Ok(Vec::new());
    }
    let known_env = backend.known_env_names(base)?;
    let mut first_party = backend.first_party_names(base)?;
    first_party.extend(backend.first_party_names(head)?);
    backend.set_measure_context(known_env, first_party);
    let base_m = backend.measure_base(base, &base_paths)?;
    let head_m = backend.measure_head(head, &head_paths)?;
    let moves = backend.module_moves(head, &changes)?;
    let mut findings = backend.compare(&base_m, &head_m, &changes, &moves);
    backend.apply_allows(&mut findings, &head_m);
    Ok(keep_unallowed(findings))
}

/// The error for a manifest row with no base (upstream
/// `raise RuntimeError(row["head"] or "no base revision")`).
pub fn missing_base_error(row: &ManifestRow) -> String {
    if row.head.is_empty() {
        "no base revision".to_string()
    } else {
        row.head.clone()
    }
}

fn finding_json(finding: &ReplayFinding) -> String {
    let allowed = match finding.allowed_reason.as_deref() {
        Some(reason) => quoted(reason),
        None => "null".to_string(),
    };
    format!(
        "{{\"path\": {}, \"rule\": {}, \"scope\": {}, \"line\": {}, \"detail\": {}, \"blocking\": {}, \"allowed_reason\": {allowed}}}",
        quoted(&finding.path),
        quoted(&finding.rule),
        quoted(&finding.scope),
        finding.line,
        quoted(&finding.detail),
        finding.blocking,
    )
}

/// One `replay.jsonl` success row: `{**row, "findings": findings}`
/// with `json.dumps` default separators.
pub fn jsonl_success_row(row: &ManifestRow, findings: &[ReplayFinding]) -> String {
    let body: Vec<String> = findings.iter().map(finding_json).collect();
    format!(
        "{{\"number\": {}, \"title\": {}, \"base\": {}, \"head\": {}, \"findings\": [{}]}}",
        row.number,
        quoted(&row.title),
        quoted(&row.base),
        quoted(&row.head),
        body.join(", "),
    )
}

/// One `replay.jsonl` error row: `{**row, "error": str}`.
pub fn jsonl_error_row(row: &ManifestRow, error: &str) -> String {
    format!(
        "{{\"number\": {}, \"title\": {}, \"base\": {}, \"head\": {}, \"error\": {}}}",
        row.number,
        quoted(&row.title),
        quoted(&row.base),
        quoted(&row.head),
        quoted(error),
    )
}

/// Per-rule totals in `Counter.most_common` order: findings descending,
/// ties in first-seen order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayTotals {
    /// `(rule, findings, prs)` in print order.
    pub rule_counts: Vec<(String, usize, usize)>,
    pub blocked_prs: usize,
}

/// Tally one finding list per measured PR (upstream `per_rule` /
/// `prs_per_rule` / `blocked` accumulation).
pub fn tally(results: &[Vec<ReplayFinding>]) -> ReplayTotals {
    let mut counts: HashMap<String, (usize, usize, usize)> = HashMap::new();
    let mut blocked_prs = 0;
    for findings in results {
        let mut seen_in_pr = HashSet::new();
        let mut pr_blocked = false;
        for finding in findings {
            if !counts.contains_key(&finding.rule) {
                let order = counts.len();
                counts.insert(finding.rule.clone(), (0, 0, order));
            }
            let entry = counts.get_mut(&finding.rule).expect("just inserted");
            entry.0 += 1;
            if seen_in_pr.insert(finding.rule.clone()) {
                entry.1 += 1;
            }
            pr_blocked = pr_blocked || finding.blocking;
        }
        if pr_blocked {
            blocked_prs += 1;
        }
    }
    let mut ordered: Vec<(String, usize, usize, usize)> = counts
        .into_iter()
        .map(|(rule, (findings, prs, order))| (rule, findings, prs, order))
        .collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.3.cmp(&b.3)));
    ReplayTotals {
        rule_counts: ordered
            .into_iter()
            .map(|(rule, findings, prs, _)| (rule, findings, prs))
            .collect(),
        blocked_prs,
    }
}

/// `f"{rule:<11} findings {count:>4}  PRs {prs:>4}"` (upstream print).
pub fn format_rule_line(rule: &str, findings: usize, prs: usize) -> String {
    format!("{rule:<11} findings {findings:>4}  PRs {prs:>4}")
}

/// `f"{blocked} of {measured} measured PRs had at least one blocking
/// finding"` (upstream print).
pub fn format_blocked_line(blocked: usize, measured: usize) -> String {
    format!("{blocked} of {measured} measured PRs had at least one blocking finding")
}

/// `f"{len} of {total} PRs could not be measured: #n, ... (errors in
/// <replay.jsonl>)"` (upstream print).
pub fn format_unmeasured_line(unmeasured: &[i64], total: usize, replay_path: &Path) -> String {
    let numbers: Vec<String> = unmeasured.iter().map(|n| format!("#{n}")).collect();
    format!(
        "{} of {total} PRs could not be measured: {} (errors in {})",
        unmeasured.len(),
        numbers.join(", "),
        replay_path.display(),
    )
}

/// The printed report plus the process exit (upstream `main` tail: exit 1
/// when any PR went unmeasured, else 0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaySummary {
    pub rule_lines: Vec<String>,
    pub blocked_line: String,
    pub unmeasured_line: Option<String>,
    pub exit_code: i32,
}

/// Summarize measured results; `unmeasured` holds manifest-order PR numbers.
pub fn summarize_run(
    results: &[Vec<ReplayFinding>],
    unmeasured: &[i64],
    total: usize,
    replay_path: &Path,
) -> ReplaySummary {
    let totals = tally(results);
    let measured = total - unmeasured.len();
    ReplaySummary {
        rule_lines: totals
            .rule_counts
            .iter()
            .map(|(rule, findings, prs)| format_rule_line(rule, *findings, *prs))
            .collect(),
        blocked_line: format_blocked_line(totals.blocked_prs, measured),
        unmeasured_line: if unmeasured.is_empty() {
            None
        } else {
            Some(format_unmeasured_line(unmeasured, total, replay_path))
        },
        exit_code: if unmeasured.is_empty() { 0 } else { 1 },
    }
}

/// Which sample to replay (upstream `--merged` / `--manifest` group).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SampleMode {
    Merged(String),
    Manifest(PathBuf),
}

/// Parsed `code_health.replay` argv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayArgs {
    pub mode: SampleMode,
    pub limit: usize,
    pub out: PathBuf,
}

fn take_value(flag: &str, inline: Option<&str>, rest: &mut Vec<String>) -> Result<String, String> {
    if let Some(value) = inline {
        return Ok(value.to_string());
    }
    rest.pop()
        .ok_or_else(|| format!("argument {flag}: expected one argument"))
}

/// Parse argv (including the program name) like upstream `argparse`:
/// `--merged WINDOW` or `--manifest PATH` (exactly one), `--limit INT`
/// (default 300), required `--out DIR`. Both `--flag value` and
/// `--flag=value` forms are accepted.
pub fn parse_args(argv: &[String]) -> Result<ReplayArgs, String> {
    let mut merged: Option<String> = None;
    let mut manifest: Option<PathBuf> = None;
    let mut limit = DEFAULT_LIMIT;
    let mut out: Option<PathBuf> = None;
    let mut rest: Vec<String> = argv.iter().skip(1).rev().cloned().collect();
    while let Some(arg) = rest.pop() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_string(), Some(value.to_string()))
            }
            _ if arg.starts_with("--") => (arg.clone(), None),
            _ => return Err(format!("unrecognized arguments: {arg}")),
        };
        match flag.as_str() {
            "--merged" => merged = Some(take_value("--merged", inline.as_deref(), &mut rest)?),
            "--manifest" => {
                manifest = Some(PathBuf::from(take_value(
                    "--manifest",
                    inline.as_deref(),
                    &mut rest,
                )?));
            }
            "--limit" => {
                let raw = take_value("--limit", inline.as_deref(), &mut rest)?;
                limit = raw
                    .parse::<usize>()
                    .map_err(|_| format!("argument --limit: invalid int value: '{raw}'"))?;
            }
            "--out" => {
                out = Some(PathBuf::from(take_value(
                    "--out",
                    inline.as_deref(),
                    &mut rest,
                )?));
            }
            _ => return Err(format!("unrecognized arguments: {flag}")),
        }
    }
    if merged.is_some() && manifest.is_some() {
        return Err("argument --manifest: not allowed with argument --merged".to_string());
    }
    let mode = match (merged, manifest) {
        (Some(window), None) => SampleMode::Merged(window),
        (None, Some(path)) => SampleMode::Manifest(path),
        _ => return Err("one of the arguments --merged --manifest is required".to_string()),
    };
    let Some(out) = out else {
        return Err("the following arguments are required: --out".to_string());
    };
    Ok(ReplayArgs { mode, limit, out })
}

/// Write `<out>/manifest.json` and `<out>/replay.jsonl` (upstream `main`
/// file writes; one row per line plus a trailing newline each).
pub fn write_run_outputs(
    out_dir: &Path,
    manifest_text: &str,
    jsonl_lines: &[String],
) -> Result<(), String> {
    std::fs::create_dir_all(out_dir)
        .map_err(|err| format!("cannot create {}: {err}", out_dir.display()))?;
    std::fs::write(out_dir.join("manifest.json"), manifest_text)
        .map_err(|err| format!("cannot write manifest.json: {err}"))?;
    let mut body = String::new();
    for line in jsonl_lines {
        body.push_str(line);
        body.push('\n');
    }
    std::fs::write(out_dir.join("replay.jsonl"), body)
        .map_err(|err| format!("cannot write replay.jsonl: {err}"))?;
    Ok(())
}
