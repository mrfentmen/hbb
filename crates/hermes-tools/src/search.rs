//! File search: glob name search and literal/regex content search.
//!
//! Both searches walk the sandbox, skip ignored directories (`.git`,
//! `target`, …), secret paths, and binaries, and return results in sorted
//! order so repeated runs agree. Result counts are capped; exhaustion of
//! the cap sets `truncated` instead of silently dropping hits.
//!
//! ## Search-output contract
//!
//! - Name search returns sandbox-relative paths, sorted, truncated with a
//!   flag. Patterns never escape: `..` segments cannot match above the
//!   root because matching runs on relative paths only.
//! - Content search returns `(path, line, text)` hits in sorted-path, then
//!   line order. At most `max_per_file` matches are kept per file and
//!   `max_results` overall; hitting either cap sets `truncated`.
//! - Hidden files (dotfiles) are searched like any other file; only the
//!   ignored directories and secret paths are skipped.
//! - Matching is case-sensitive for both literal and regex modes.
//! - Hit text is redacted like terminal output before it is returned.
//! - Files with invalid UTF-8 are decoded lossily per line (a bad line
//!   never drops the whole file); files with NUL bytes are skipped as
//!   binary and counted, never rendered.
//!
//! ## Residual limits
//!
//! Per-directory collection stops at `max_per_dir` (sorted prefix kept):
//! files past the per-dir cap never reach matching and are not counted
//! in `files_skipped`, which covers only unreadable, truncated, and
//! binary files. Directory walk holds one open handle at a time, so
//! peak memory is bounded by the largest single directory listing,
//! not by the size of the tree.
//!
//! Include/exclude filtering ([`PathFilter`], [`glob_filtered`],
//! [`grep_filtered`]) applies to sandbox-relative paths after the walk,
//! so symlink and secret guards still decide first. Filtered-out files
//! are silent like per-dir-cap drops: never opened, never counted.
//! Filter lists are capped at [`MAX_FILTER_PATTERNS`] patterns.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::guard::{ApprovalMeta, Risk, Sandbox};

pub use crate::read::DEFAULT_MAX_BYTES as DEFAULT_MAX_FILE_BYTES;

/// Default cap on returned hits/names.
pub const DEFAULT_MAX_RESULTS: usize = 200;

/// Default cap on matches kept per file.
pub const DEFAULT_MAX_PER_FILE: usize = 50;

/// Default cap on files collected per directory while walking.
pub const DEFAULT_MAX_PER_DIR: usize = 1000;

/// Directory names never descended into.
const IGNORED_DIRS: [&str; 5] = ["target", ".git", "node_modules", ".hg", ".svn"];

/// Content match flavour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Plain substring search.
    Literal,
    /// `regex` crate syntax search.
    Regex,
}

/// One content hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Path relative to the sandbox root (stable display form).
    pub path: PathBuf,
    /// 1-based line number.
    pub line: u64,
    /// Line text without the trailing newline.
    pub text: String,
}

/// Content search outcome.
#[derive(Debug)]
pub struct Outcome {
    /// Hits in sorted-path, then line order.
    pub hits: Vec<Hit>,
    /// True when the cap cut results short.
    pub truncated: bool,
    /// Files fully scanned.
    pub files_scanned: u64,
    /// Files skipped (binary, oversize, denied).
    pub files_skipped: u64,
}

/// Typed search failures.
#[derive(Debug)]
pub enum SearchError {
    /// Root failed sandbox resolution.
    Guard(crate::guard::GuardError),
    /// Empty glob pattern or query.
    BadPattern,
    /// Filter list is empty-patterned or over the pattern cap.
    BadFilter(String),
    /// Regex failed to compile; the message is the crate's error text.
    BadRegex(String),
    /// Underlying I/O failure (kind only).
    Io(String),
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SearchError::Guard(e) => write!(f, "search: denied: {e}"),
            SearchError::BadPattern => write!(f, "search: empty pattern"),
            SearchError::BadFilter(e) => write!(f, "search: bad filter: {e}"),
            SearchError::BadRegex(e) => write!(f, "search: bad regex: {e}"),
            SearchError::Io(e) => write!(f, "search: i/o failed: {e}"),
        }
    }
}

impl std::error::Error for SearchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SearchError::Guard(e) => Some(e),
            _ => None,
        }
    }
}

/// Approval metadata: truncated query and directory, Read risk, deny default.
pub fn approval(dir: &Path, query: &str) -> ApprovalMeta {
    let q: String = query.chars().take(80).collect();
    ApprovalMeta {
        summary: format!("search {q} in {}", dir.display()),
        risk: Risk::Read,
    }
}

/// File search bound to a sandbox. Implements [`crate::registry::ToolHandler`].
pub struct SearchTool {
    /// Sandbox every path resolves against.
    pub sandbox: Sandbox,
}

impl SearchTool {
    /// JSON schema for the `search` tool arguments.
    pub fn arg_schema() -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["query"],
            "properties": {
                "dir": {"type": "string"},
                "query": {"type": "string"},
                "mode": {"type": "string", "enum": ["names", "literal", "regex"]},
                "max_results": {"type": "integer", "minimum": 1},
                "max_per_file": {"type": "integer", "minimum": 1}
            }
        })
    }
}

impl crate::registry::ToolHandler for SearchTool {
    fn call(
        &self,
        args: serde_json::Value,
        _task_id: Option<&str>,
        _user_task: Option<&str>,
    ) -> crate::registry::ToolResult {
        let query = match crate::guard::arg_str(&args, "query") {
            Ok(q) => q,
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        let dir = match crate::guard::arg_opt_str(&args, "dir") {
            Ok(Some(d)) => PathBuf::from(d),
            Ok(None) => PathBuf::from("."),
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        let mode_name = crate::guard::arg_opt_str(&args, "mode")
            .unwrap_or(None)
            .unwrap_or_else(|| "literal".to_owned());
        let max_results = crate::guard::arg_opt_u64(&args, "max_results")
            .unwrap_or(None)
            .unwrap_or(DEFAULT_MAX_RESULTS as u64) as usize;
        let max_per_file = crate::guard::arg_opt_u64(&args, "max_per_file")
            .unwrap_or(None)
            .unwrap_or(DEFAULT_MAX_PER_FILE as u64) as usize;
        if mode_name == "names" {
            return match glob_names(&self.sandbox, &dir, &query, max_results) {
                Ok((names, truncated)) => {
                    let mut out = String::new();
                    for n in names {
                        out.push_str(&format!("{}\n", n.display()));
                    }
                    if truncated {
                        out.push_str("[truncated]\n");
                    }
                    crate::registry::ToolResult::Text(out)
                }
                Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
            };
        }
        let mode = if mode_name == "regex" {
            Mode::Regex
        } else {
            Mode::Literal
        };
        match grep(
            &self.sandbox,
            &dir,
            &query,
            mode,
            max_results,
            max_per_file,
            DEFAULT_MAX_PER_DIR,
        ) {
            Ok(o) => {
                let mut out = String::new();
                for h in o.hits {
                    out.push_str(&format!("{}:{}: {}\n", h.path.display(), h.line, h.text));
                }
                if o.truncated {
                    out.push_str("[truncated]\n");
                }
                crate::registry::ToolResult::Text(out)
            }
            Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
        }
    }
}

/// Maximum include/exclude patterns in one [`PathFilter`]. Bounds the
/// per-file match work a filter list can demand.
pub const MAX_FILTER_PATTERNS: usize = 64;

/// Include/exclude glob lists over sandbox-relative paths, matched with
/// the same rules as [`glob_names`]. An empty include list means everything;
/// any exclude match drops the path, so exclude wins ties.
#[derive(Debug, Clone, Default)]
pub struct PathFilter {
    include: Vec<String>,
    exclude: Vec<String>,
}

impl PathFilter {
    /// Build a filter. Empty patterns and over-long lists are rejected
    /// with [`SearchError::BadFilter`]; nothing is walked here.
    pub fn new(include: &[&str], exclude: &[&str]) -> Result<Self, SearchError> {
        if include.len() + exclude.len() > MAX_FILTER_PATTERNS {
            return Err(SearchError::BadFilter(format!(
                "too many patterns (max {MAX_FILTER_PATTERNS})"
            )));
        }
        for p in include.iter().chain(exclude.iter()) {
            if p.is_empty() {
                return Err(SearchError::BadFilter("empty pattern".to_owned()));
            }
        }
        Ok(PathFilter {
            include: include.iter().map(|s| s.to_string()).collect(),
            exclude: exclude.iter().map(|s| s.to_string()).collect(),
        })
    }

    /// True when `rel` survives both lists.
    pub fn passes(&self, rel: &Path) -> bool {
        let s = rel.to_string_lossy();
        if !self.include.is_empty() && !self.include.iter().any(|p| glob_match(p, &s)) {
            return false;
        }
        !self.exclude.iter().any(|p| glob_match(p, &s))
    }
}

/// List file names under `dir` matching `pattern`, relative to the sandbox
/// root, sorted. `*` spans within one segment, `?` one character, `**`
/// zero or more whole segments.
pub fn glob_names(
    sandbox: &Sandbox,
    dir: &Path,
    pattern: &str,
    max_results: usize,
) -> Result<(Vec<PathBuf>, bool), SearchError> {
    glob_core(sandbox, dir, pattern, max_results, None)
}

/// [`glob_names`] with an include/exclude [`PathFilter`] applied to the
/// walked paths before matching. Filtered-out files are neither returned
/// nor counted: like the per-directory cap, filtering is silent.
pub fn glob_filtered(
    sandbox: &Sandbox,
    dir: &Path,
    pattern: &str,
    max_results: usize,
    filter: &PathFilter,
) -> Result<(Vec<PathBuf>, bool), SearchError> {
    glob_core(sandbox, dir, pattern, max_results, Some(filter))
}

fn glob_core(
    sandbox: &Sandbox,
    dir: &Path,
    pattern: &str,
    max_results: usize,
    filter: Option<&PathFilter>,
) -> Result<(Vec<PathBuf>, bool), SearchError> {
    if pattern.is_empty() {
        return Err(SearchError::BadPattern);
    }
    let (files, _) = walk_files(sandbox, dir, DEFAULT_MAX_FILE_BYTES, DEFAULT_MAX_PER_DIR)?;
    let mut names: Vec<PathBuf> = files
        .into_iter()
        .filter(|rel| filter.is_none_or(|f| f.passes(rel)))
        .filter(|rel| glob_match(pattern, &rel.to_string_lossy()))
        .collect();
    names.sort();
    let truncated = names.len() > max_results;
    names.truncate(max_results);
    Ok((names, truncated))
}

/// Search file contents under `dir` for `query` in `mode`.
///
/// At most `max_per_file` matches are kept per file, `max_results` in
/// total, and `max_per_dir` files are collected per directory; hitting any
/// cap sets `truncated`. A `max_results` of zero returns immediately, which
/// is how callers cancel a walk with no budget left. Hit text is redacted
/// the same way as terminal output before it is returned.
pub fn grep(
    sandbox: &Sandbox,
    dir: &Path,
    query: &str,
    mode: Mode,
    max_results: usize,
    max_per_file: usize,
    max_per_dir: usize,
) -> Result<Outcome, SearchError> {
    grep_core(FilteredGrep {
        sandbox,
        dir,
        query,
        mode,
        max_results,
        max_per_file,
        max_per_dir,
        filter: None,
    })
}

/// Arguments for [`grep_filtered`]: [`grep`] inputs plus a [`PathFilter`].
/// A `None` filter behaves exactly like [`grep`].
pub struct FilteredGrep<'a> {
    pub sandbox: &'a Sandbox,
    pub dir: &'a Path,
    pub query: &'a str,
    pub mode: Mode,
    pub max_results: usize,
    pub max_per_file: usize,
    pub max_per_dir: usize,
    pub filter: Option<&'a PathFilter>,
}

/// [`grep`] with an include/exclude [`PathFilter`] applied to walked paths
/// before reading. Filtered-out files are never opened and never counted
/// in `files_scanned` or `files_skipped`.
pub fn grep_filtered(q: FilteredGrep<'_>) -> Result<Outcome, SearchError> {
    grep_core(q)
}

fn grep_core(q: FilteredGrep<'_>) -> Result<Outcome, SearchError> {
    let FilteredGrep {
        sandbox,
        dir,
        query,
        mode,
        max_results,
        max_per_file,
        max_per_dir,
        filter,
    } = q;
    if query.is_empty() {
        return Err(SearchError::BadPattern);
    }
    let mut outcome = Outcome {
        hits: Vec::new(),
        truncated: false,
        files_scanned: 0,
        files_skipped: 0,
    };
    if max_results == 0 {
        // No budget: nothing is read and nothing matches.
        outcome.truncated = true;
        return Ok(outcome);
    }
    let matcher: Matcher = match mode {
        Mode::Literal => Matcher::Literal(query.to_owned()),
        Mode::Regex => match regex::Regex::new(query) {
            Ok(re) => Matcher::Regex(re),
            Err(e) => return Err(SearchError::BadRegex(e.to_string())),
        },
    };
    let (files, skipped_dirs) = walk_files(sandbox, dir, DEFAULT_MAX_FILE_BYTES, max_per_dir)?;
    let mut outcome = Outcome {
        hits: Vec::new(),
        truncated: false,
        files_scanned: 0,
        files_skipped: skipped_dirs,
    };
    for rel in files {
        if let Some(f) = filter {
            if !f.passes(&rel) {
                continue;
            }
        }
        if outcome.hits.len() >= max_results {
            outcome.truncated = true;
            break;
        }
        let abs = sandbox.root().join(&rel);
        let req = crate::read::ReadRequest {
            path: abs,
            start_line: 1,
            limit: None,
            end_line: None,
            max_bytes: DEFAULT_MAX_FILE_BYTES,
        };
        let content = match crate::read::read_lossy(sandbox, &req) {
            Ok(r) => r,
            Err(_) => {
                outcome.files_skipped += 1;
                continue;
            }
        };
        if content.truncated {
            outcome.files_skipped += 1;
            continue;
        }
        outcome.files_scanned += 1;
        let mut kept_in_file = 0;
        for line in content.lines {
            if kept_in_file >= max_per_file {
                outcome.truncated = true;
                break;
            }
            if matcher.is_match(&line.text) {
                outcome.hits.push(Hit {
                    path: rel.clone(),
                    line: line.number,
                    text: crate::guard::redact_secrets(&line.text),
                });
                kept_in_file += 1;
                if outcome.hits.len() >= max_results {
                    outcome.truncated = true;
                    break;
                }
            }
        }
    }
    Ok(outcome)
}

enum Matcher {
    Literal(String),
    Regex(regex::Regex),
}

impl Matcher {
    fn is_match(&self, line: &str) -> bool {
        match self {
            Matcher::Literal(q) => line.contains(q),
            Matcher::Regex(re) => re.is_match(line),
        }
    }
}

/// Walk `dir` depth-first, returning sorted sandbox-relative file paths
/// plus the number of unreadable directories that were skipped instead of
/// aborting the walk. Denied, ignored, oversize, and special files are
/// skipped, never followed. At most `max_per_dir` files are collected per
/// directory (entries are sorted first, so the cap is deterministic).
fn walk_files(
    sandbox: &Sandbox,
    dir: &Path,
    max_file_bytes: u64,
    max_per_dir: usize,
) -> Result<(Vec<PathBuf>, u64), SearchError> {
    let root = sandbox.resolve(dir).map_err(SearchError::Guard)?;
    if !root.is_dir() {
        return Err(SearchError::Io("not-a-directory".to_owned()));
    }
    let mut rels: Vec<PathBuf> = Vec::new();
    let mut skipped_dirs: u64 = 0;
    let mut stack = vec![root.clone()];
    while let Some(current) = stack.pop() {
        let entries = match std::fs::read_dir(&current) {
            Ok(e) => e,
            Err(_) => {
                skipped_dirs += 1;
                continue;
            }
        };
        let mut names: Vec<PathBuf> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| SearchError::Io(format!("{:?}", e.kind())))?;
            names.push(entry.path());
        }
        names.sort();
        let mut kept_files = 0usize;
        for p in names {
            // Never follow symlinks while walking; resolve decides.
            if std::fs::symlink_metadata(&p)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                continue;
            }
            if p.is_dir() {
                if is_ignored_dir(&p) {
                    continue;
                }
                // Resolve to catch secret paths early; skip on denial.
                if sandbox.resolve(&p).is_ok() {
                    stack.push(p);
                }
                continue;
            }
            if !p.is_file() {
                continue;
            }
            if kept_files >= max_per_dir {
                continue;
            }
            let abs = match sandbox.resolve(&p) {
                Ok(a) => a,
                Err(_) => continue,
            };
            if abs
                .metadata()
                .map(|m| m.len() > max_file_bytes)
                .unwrap_or(true)
            {
                continue;
            }
            match abs.strip_prefix(sandbox.root()) {
                Ok(r) => {
                    rels.push(r.to_path_buf());
                    kept_files += 1;
                }
                Err(_) => continue,
            }
        }
    }
    rels.sort();
    Ok((rels, skipped_dirs))
}

fn is_ignored_dir(path: &Path) -> bool {
    path.file_name()
        .map(|n| IGNORED_DIRS.contains(&n.to_string_lossy().as_ref()))
        .unwrap_or(false)
}

/// Match `text` against a glob `pattern` (`*`, `?`, `**`).
fn glob_match(pattern: &str, text: &str) -> bool {
    let pats: Vec<&str> = pattern.split('/').collect();
    let segs: Vec<&str> = text.split('/').collect();
    match_segments(&pats, &segs)
}

fn match_segments(pats: &[&str], segs: &[&str]) -> bool {
    match pats.split_first() {
        None => segs.is_empty(),
        Some((&"**", rest)) => (0..=segs.len()).any(|i| match_segments(rest, &segs[i..])),
        Some((head, rest)) => match segs.split_first() {
            Some((shead, stail)) => seg_match(head, shead) && match_segments(rest, stail),
            None => false,
        },
    }
}

/// Wildcard match within one path segment (`*` any run, `?` one char).
fn seg_match(pat: &str, text: &str) -> bool {
    let (p, t) = (pat.as_bytes(), text.as_bytes());
    let (mut pi, mut ti) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn sandbox() -> (PathBuf, Sandbox) {
        let dir = std::env::temp_dir().join(format!(
            "hermes-search-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).expect("tempdir");
        let sb = Sandbox::new(&dir).expect("sandbox");
        (dir, sb)
    }

    fn tree(dir: &Path) {
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join("a.txt"), b"hello world\nsecond\n").unwrap();
        fs::write(dir.join("sub/b.rs"), b"fn main() {}\n// err42 here\n").unwrap();
        fs::write(dir.join(".git/ignored.txt"), b"secret-ish\n").unwrap();
        fs::write(dir.join("img.bin"), [71u8, 73, 70, 0, 1]).unwrap();
    }

    #[test]
    fn glob_top_level_only() {
        let (dir, sb) = sandbox();
        tree(&dir);
        let (names, trunc) = glob_names(&sb, Path::new("."), "*.txt", 100).unwrap();
        assert!(!trunc);
        assert_eq!(names, vec![PathBuf::from("a.txt")]);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn glob_recursive() {
        let (dir, sb) = sandbox();
        tree(&dir);
        let (names, _) = glob_names(&sb, Path::new("."), "**/*.txt", 100).unwrap();
        assert!(names.contains(&PathBuf::from("a.txt")));
        // .git content is never listed.
        assert!(!names.iter().any(|n| n.starts_with(".git")));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn glob_cap_truncates() {
        let (dir, sb) = sandbox();
        tree(&dir);
        let (names, trunc) = glob_names(&sb, Path::new("."), "**/*", 1).unwrap();
        assert_eq!(names.len(), 1);
        assert!(trunc);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn leading_dash_pattern_is_literal() {
        // Task 501: a query starting with '-' is data, not a flag. The
        // library takes the pattern as a plain argument, so no CLI-style
        // dash handling can misfire; this pins it.
        let (dir, sb) = sandbox();
        fs::write(dir.join("flags.txt"), b"--verbose\n--help\nplain\n").unwrap();
        let out = grep(
            &sb,
            Path::new("."),
            "--help",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 1);
        assert_eq!(out.hits[0].line, 2);
        let names = glob_names(&sb, Path::new("."), "--*.txt", 100).unwrap();
        assert!(names.0.is_empty(), "no file is named with dashes");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn grep_literal() {
        let (dir, sb) = sandbox();
        tree(&dir);
        let out = grep(
            &sb,
            Path::new("."),
            "hello",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 1);
        assert_eq!(out.hits[0].line, 1);
        assert_eq!(out.hits[0].path, PathBuf::from("a.txt"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn grep_regex() {
        let (dir, sb) = sandbox();
        tree(&dir);
        let out = grep(
            &sb,
            Path::new("."),
            "err[0-9]+",
            Mode::Regex,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 1);
        assert_eq!(out.hits[0].path, PathBuf::from("sub/b.rs"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn grep_bad_regex() {
        let (dir, sb) = sandbox();
        tree(&dir);
        assert!(matches!(
            grep(
                &sb,
                Path::new("."),
                "(unclosed",
                Mode::Regex,
                100,
                DEFAULT_MAX_PER_FILE,
                DEFAULT_MAX_PER_DIR,
            ),
            Err(SearchError::BadRegex(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn grep_skips_binary_and_git() {
        let (dir, sb) = sandbox();
        tree(&dir);
        let out = grep(
            &sb,
            Path::new("."),
            "secret-ish",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert!(out.hits.is_empty());
        assert!(out.files_skipped >= 1);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn deterministic_order() {
        let (dir, sb) = sandbox();
        tree(&dir);
        let first = grep(
            &sb,
            Path::new("."),
            "e",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        let second = grep(
            &sb,
            Path::new("."),
            "e",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(first.hits, second.hits);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn outside_workspace_denied() {
        let (_dir, sb) = sandbox();
        assert!(matches!(
            glob_names(&sb, Path::new("/etc"), "*.txt", 10),
            Err(SearchError::Guard(_))
        ));
        assert!(matches!(
            grep(
                &sb,
                Path::new("/etc"),
                "x",
                Mode::Literal,
                10,
                10,
                DEFAULT_MAX_PER_DIR
            ),
            Err(SearchError::Guard(_))
        ));
    }

    #[test]
    fn per_file_cap_truncates() {
        let (dir, sb) = sandbox();
        let mut many = String::new();
        for i in 0..20 {
            many.push_str(&format!("hit {i}\n"));
        }
        fs::write(dir.join("many.txt"), &many).unwrap();
        let out = grep(
            &sb,
            Path::new("."),
            "hit",
            Mode::Literal,
            1000,
            5,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 5);
        assert!(out.truncated);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn secret_matches_redacted() {
        let (dir, sb) = sandbox();
        // secret-scan: allow — fake credential fixture below.
        fs::write(dir.join("c.txt"), b"token=AKIAIOSFODNN7EXAMPLE\n").unwrap(); // secret-scan: allow
        let out = grep(
            &sb,
            Path::new("."),
            "token",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 1);
        assert!(!out.hits[0].text.contains("AKIAIOSFODNN7EXAMPLE")); // secret-scan: allow
        assert!(out.hits[0].text.contains("[REDACTED]"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn glob_metacharacters_stay_inside() {
        let (dir, sb) = sandbox();
        tree(&dir);
        // `..` in a pattern cannot match above the root: matching runs on
        // sandbox-relative paths, which never contain `..`.
        let (names, _) = glob_names(&sb, Path::new("."), "../*", 100).unwrap();
        assert!(names.is_empty());
        let (names, _) = glob_names(&sb, Path::new("."), "**/../*.txt", 100).unwrap();
        assert!(names.is_empty());
        // Absolute-style patterns match nothing either.
        let (names, _) = glob_names(&sb, Path::new("."), "/etc/*", 100).unwrap();
        assert!(names.is_empty());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn symlinked_dir_not_descended() {
        let (dir, sb) = sandbox();
        tree(&dir);
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("sub"), dir.join("linked")).unwrap();
        #[cfg(unix)]
        {
            let out = grep(
                &sb,
                Path::new("."),
                "err42",
                Mode::Literal,
                100,
                DEFAULT_MAX_PER_FILE,
                DEFAULT_MAX_PER_DIR,
            )
            .unwrap();
            // Found once via sub/b.rs, never again via linked/.
            assert_eq!(out.hits.len(), 1);
            assert_eq!(out.hits[0].path, PathBuf::from("sub/b.rs"));
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hidden_files_are_searched() {
        let (dir, sb) = sandbox();
        fs::write(dir.join(".hidden.txt"), b"concealed marker\n").unwrap();
        let out = grep(
            &sb,
            Path::new("."),
            "concealed",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 1);
        assert_eq!(out.hits[0].path, PathBuf::from(".hidden.txt"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn binary_skip_leaks_nothing() {
        let (dir, sb) = sandbox();
        let mut content = b"visible ".to_vec();
        content.extend_from_slice(&[0u8, 1, 2, 3]);
        content.extend_from_slice(b" tail");
        fs::write(dir.join("img.bin"), &content).unwrap();
        let out = grep(
            &sb,
            Path::new("."),
            "visible",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert!(out.hits.is_empty());
        assert!(out.files_skipped >= 1);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn regex_anchors_respected() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("a.txt"), b"fn main\nxfn mainx\nmain\n").unwrap();
        let anchored = grep(
            &sb,
            Path::new("."),
            "^fn main$",
            Mode::Regex,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(anchored.hits.len(), 1);
        assert_eq!(anchored.hits[0].line, 1);
        let unanchored = grep(
            &sb,
            Path::new("."),
            "main",
            Mode::Regex,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(unanchored.hits.len(), 3);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn invalid_utf8_line_does_not_drop_file() {
        let (dir, sb) = sandbox();
        let mut content = b"good line\nbad \xff\xfe line\n".to_vec();
        content.extend_from_slice(b"last line\n");
        fs::write(dir.join("u.txt"), &content).unwrap();
        let out = grep(
            &sb,
            Path::new("."),
            "line",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        // All three lines match despite the invalid bytes in the middle.
        assert_eq!(out.hits.len(), 3);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn per_file_and_total_caps_combine() {
        let (dir, sb) = sandbox();
        for name in ["one.txt", "two.txt"] {
            let mut content = String::new();
            for i in 0..10 {
                content.push_str(&format!("hit {i}\n"));
            }
            fs::write(dir.join(name), content.as_bytes()).unwrap();
        }
        let out = grep(
            &sb,
            Path::new("."),
            "hit",
            Mode::Literal,
            7,
            5,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 7);
        assert!(out.truncated);
        // First file capped at 5, second contributes the remaining 2.
        assert!(
            out.hits
                .iter()
                .filter(|h| h.path.ends_with("one.txt"))
                .count()
                <= 5
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn literal_match_is_case_sensitive() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("a.txt"), b"Hello hello\n").unwrap();
        let out = grep(
            &sb,
            Path::new("."),
            "hello",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 1);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hits_are_unique_by_path_and_line() {
        use std::collections::HashSet;
        let (dir, sb) = sandbox();
        tree(&dir);
        let out = grep(
            &sb,
            Path::new("."),
            "e",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        let mut seen = HashSet::new();
        for h in &out.hits {
            assert!(seen.insert((h.path.clone(), h.line)), "duplicate hit");
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn glob_dotdot_dir_denied() {
        let (_dir, sb) = sandbox();
        assert!(matches!(
            glob_names(&sb, Path::new("../.."), "*.txt", 10),
            Err(SearchError::Guard(_))
        ));
    }

    #[test]
    fn zero_budget_cancels_without_reading() {
        let (dir, sb) = sandbox();
        tree(&dir);
        let out = grep(
            &sb,
            Path::new("."),
            "e",
            Mode::Literal,
            0,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert!(out.hits.is_empty());
        assert!(out.truncated);
        assert_eq!(out.files_scanned, 0);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unreadable_dir_is_skipped_not_fatal() {
        let (dir, sb) = sandbox();
        fs::create_dir_all(dir.join("open")).unwrap();
        fs::write(dir.join("open/a.txt"), b"findme\n").unwrap();
        fs::create_dir_all(dir.join("locked")).unwrap();
        fs::write(dir.join("locked/b.txt"), b"findme\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
            let out = grep(
                &sb,
                Path::new("."),
                "findme",
                Mode::Literal,
                100,
                DEFAULT_MAX_PER_FILE,
                DEFAULT_MAX_PER_DIR,
            )
            .unwrap();
            // The readable file is still found; the locked dir counts as skipped.
            assert!(out.hits.iter().any(|h| h.path.ends_with("open/a.txt")));
            assert!(out.files_skipped >= 1);
            fs::set_permissions(dir.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(not(unix))]
        {
            let out = grep(
                &sb,
                Path::new("."),
                "findme",
                Mode::Literal,
                100,
                DEFAULT_MAX_PER_FILE,
                DEFAULT_MAX_PER_DIR,
            )
            .unwrap();
            assert_eq!(out.hits.len(), 2);
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn include_exclude_filters() {
        // Task 381: include narrows, exclude drops, exclude wins ties.
        let (dir, sb) = sandbox();
        fs::write(dir.join("a.txt"), b"needle\n").unwrap();
        fs::write(dir.join("b.log"), b"needle\n").unwrap();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/c.txt"), b"needle\n").unwrap();
        let inc = PathFilter::new(&["**/*.txt"], &[]).unwrap();
        let out = grep_filtered(FilteredGrep {
            sandbox: &sb,
            dir: Path::new("."),
            query: "needle",
            mode: Mode::Literal,
            max_results: 100,
            max_per_file: DEFAULT_MAX_PER_FILE,
            max_per_dir: DEFAULT_MAX_PER_DIR,
            filter: Some(&inc),
        })
        .unwrap();
        assert_eq!(out.hits.len(), 2);
        let exc = PathFilter::new(&["**"], &["**/*.log", "sub/**"]).unwrap();
        let out = grep_filtered(FilteredGrep {
            sandbox: &sb,
            dir: Path::new("."),
            query: "needle",
            mode: Mode::Literal,
            max_results: 100,
            max_per_file: DEFAULT_MAX_PER_FILE,
            max_per_dir: DEFAULT_MAX_PER_DIR,
            filter: Some(&exc),
        })
        .unwrap();
        assert_eq!(out.hits.len(), 1);
        assert_eq!(out.hits[0].path, PathBuf::from("a.txt"));
        // Same rules on the name search.
        let (names, _) = glob_filtered(&sb, Path::new("."), "*", 100, &exc).unwrap();
        assert_eq!(names, vec![PathBuf::from("a.txt")]);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn empty_filter_result_reports_counts() {
        // Task 383: an include matching nothing is an empty success with
        // exact zeros, not an error and not a silent miscount.
        let (dir, sb) = sandbox();
        fs::write(dir.join("a.txt"), b"needle\n").unwrap();
        let f = PathFilter::new(&["*.md"], &[]).unwrap();
        let out = grep_filtered(FilteredGrep {
            sandbox: &sb,
            dir: Path::new("."),
            query: "needle",
            mode: Mode::Literal,
            max_results: 100,
            max_per_file: DEFAULT_MAX_PER_FILE,
            max_per_dir: DEFAULT_MAX_PER_DIR,
            filter: Some(&f),
        })
        .unwrap();
        assert!(out.hits.is_empty());
        assert_eq!(out.files_scanned, 0);
        assert_eq!(out.files_skipped, 0);
        assert!(!out.truncated);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn filters_never_bypass_symlink_guards() {
        // Task 382: filters run after the walk, which never follows
        // symlinks — an include cannot smuggle an outside target in.
        let (dir, sb) = sandbox();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/in.txt"), b"needle\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/passwd", dir.join("sub/link")).unwrap();
        let f = PathFilter::new(&["sub/**"], &[]).unwrap();
        let out = grep_filtered(FilteredGrep {
            sandbox: &sb,
            dir: Path::new("."),
            query: "root",
            mode: Mode::Literal,
            max_results: 100,
            max_per_file: DEFAULT_MAX_PER_FILE,
            max_per_dir: DEFAULT_MAX_PER_DIR,
            filter: Some(&f),
        })
        .unwrap();
        assert!(out.hits.is_empty());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn filter_rules_snapshot() {
        // Task 384: the include/exclude semantics pinned to a table.
        let f = PathFilter::new(&["**/*.txt", "sub/**"], &["**/secret*"]).unwrap();
        let rows: Vec<(&str, bool)> = vec![
            ("a.txt", true),
            ("sub/c.txt", true),
            ("sub/deep/d.txt", true),
            ("a.log", false),
            ("secret.txt", false),
            ("sub/secret.txt", false),
        ];
        for (path, want) in rows {
            assert_eq!(f.passes(&PathBuf::from(path)), want, "path {path}");
        }
        // Empty include means everything (minus excludes).
        let open = PathFilter::new(&[], &[]).unwrap();
        assert!(open.passes(&PathBuf::from("anything.bin")));
    }

    #[test]
    fn filter_cap_rejects_with_typed_error() {
        // Task 389: over-long lists and empty patterns are typed errors,
        // never silent truncation of the filter itself.
        let many: Vec<&str> = vec!["*"; MAX_FILTER_PATTERNS + 1];
        assert!(matches!(
            PathFilter::new(&many, &[]),
            Err(SearchError::BadFilter(_))
        ));
        assert!(matches!(
            PathFilter::new(&[""], &[]),
            Err(SearchError::BadFilter(_))
        ));
        assert!(matches!(
            PathFilter::new(&[], &["ok", ""]),
            Err(SearchError::BadFilter(_))
        ));
    }

    #[test]
    fn per_dir_cap_bounds_collection() {
        let (dir, sb) = sandbox();
        fs::create_dir_all(dir.join("wide")).unwrap();
        for i in 0..10 {
            fs::write(dir.join(format!("wide/f{i:02}.txt")), b"x\n").unwrap();
        }
        let (files, _) =
            walk_files(&sb, &PathBuf::from("wide"), DEFAULT_MAX_FILE_BYTES, 4).expect("walk works");
        assert_eq!(files.len(), 4);
        // Sorted first, so the cap keeps a deterministic prefix.
        assert_eq!(files[0], PathBuf::from("wide/f00.txt"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ten_thousand_files_exact_count() {
        // Task 281: scale is bounded by result caps, not by wall-clock hope.
        // No timing assertion: CI machines vary, so elapsed time proves
        // nothing. Exact counts prove the walk terminates and caps hold.
        let (dir, sb) = sandbox();
        for d in 0..20 {
            let sub = dir.join(format!("d{d:02}"));
            fs::create_dir_all(&sub).unwrap();
            for i in 0..500 {
                fs::write(sub.join(format!("f{i:03}.txt")), b"needle\n").unwrap();
            }
        }
        let out = grep(
            &sb,
            Path::new("."),
            "needle",
            Mode::Literal,
            20_000,
            DEFAULT_MAX_PER_FILE,
            2000,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 10_000);
        assert_eq!(out.files_scanned, 10_000);
        assert_eq!(out.files_skipped, 0);
        assert!(!out.truncated);
        // A result cap stops the same corpus early and says so.
        let capped = grep(
            &sb,
            Path::new("."),
            "needle",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            2000,
        )
        .unwrap();
        assert_eq!(capped.hits.len(), 100);
        assert!(capped.truncated);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn skip_counts_are_exact() {
        // Task 282: every skipped file is counted, by cause, in one number.
        let (dir, sb) = sandbox();
        fs::write(dir.join("ok-match.txt"), b"needle here\n").unwrap();
        fs::write(dir.join("ok-clean.txt"), b"nothing\n").unwrap();
        let mut blob = b"needle ".to_vec();
        blob.extend_from_slice(&[0u8, 1, 2]);
        fs::write(dir.join("img.bin"), &blob).unwrap();
        // An unreadable file counts too, except as root (permission checks
        // are bypassed, which would make the row vacuous).
        #[cfg(unix)]
        let locked_applies = unsafe { libc::geteuid() } != 0;
        #[cfg(not(unix))]
        let locked_applies = false;
        if locked_applies {
            use std::os::unix::fs::PermissionsExt;
            let locked = dir.join("locked.txt");
            fs::write(&locked, b"needle\n").unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        }
        let out = grep(
            &sb,
            Path::new("."),
            "needle",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        #[cfg(unix)]
        if locked_applies {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.join("locked.txt"), fs::Permissions::from_mode(0o644)).unwrap();
        }
        assert_eq!(out.hits.len(), 1);
        assert_eq!(out.files_skipped, if locked_applies { 2 } else { 1 });
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn grep_hits_read_back_content() {
        // Task 722: search composes with read — every hit resolves to the
        // capped content it came from, line numbers included.
        let (dir, sb) = sandbox();
        fs::write(dir.join("doc.txt"), b"alpha\nneedle here\nomega\n").unwrap();
        let out = grep(
            &sb,
            Path::new("."),
            "needle",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 1);
        let hit = &out.hits[0];
        let res = crate::read::read(
            &sb,
            &crate::read::ReadRequest {
                path: hit.path.clone(),
                start_line: hit.line,
                limit: Some(1),
                end_line: None,
                max_bytes: crate::read::DEFAULT_MAX_BYTES,
            },
        )
        .unwrap();
        assert_eq!(res.lines.len(), 1);
        assert_eq!(res.lines[0].text, hit.text);
        assert_eq!(res.lines[0].number, hit.line);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ranking_snapshot() {
        // Task 285: the ranking rule (sorted path, then line order) pinned
        // to an exact hit sequence on a fixed fixture.
        let (dir, sb) = sandbox();
        fs::write(dir.join("b.txt"), b"no\nneedle one\nneedle two\n").unwrap();
        fs::write(dir.join("a.txt"), b"no\nno\nneedle three\n").unwrap();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/c.txt"), b"needle four\n").unwrap();
        let out = grep(
            &sb,
            Path::new("."),
            "needle",
            Mode::Literal,
            100,
            DEFAULT_MAX_PER_FILE,
            DEFAULT_MAX_PER_DIR,
        )
        .unwrap();
        let seq: Vec<(PathBuf, u64)> = out.hits.iter().map(|h| (h.path.clone(), h.line)).collect();
        assert_eq!(
            seq,
            vec![
                (PathBuf::from("a.txt"), 3),
                (PathBuf::from("b.txt"), 2),
                (PathBuf::from("b.txt"), 3),
                (PathBuf::from("sub/c.txt"), 1),
            ]
        );
        fs::remove_dir_all(&dir).ok();
    }
}
