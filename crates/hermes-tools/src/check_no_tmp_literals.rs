//! Fail when first-party sources hard-code a literal `/tmp` path.
//!
//! PARITY: `scripts/check_no_tmp_literals.py` @ a6d60ed (284 LOC, ported 1:1).
//!
//! `/tmp` is not portable: Termux has no `/tmp` at all, native Windows has no
//! such directory, macOS aliases it to `/private/tmp` (breaking naive path
//! comparisons), and on most Linux distributions it is a RAM-backed tmpfs that
//! fills under Hermes load. Hermes resolves scratch space through one helper
//! (`hermes_constants.get_scratch_dir()`, exported as `TMPDIR`/`TMP`/`TEMP`);
//! prompts and skills must steer the model the same way, because a literal
//! `/tmp` in a SKILL.md or system prompt becomes a literal `/tmp` in the
//! model's shell commands on every platform.
//!
//! A line is a hit when it carries a `/tmp` path token (`/tmp`, `/tmp/...`).
//! Automatically NOT flagged (no marker needed):
//!
//! - `${TMPDIR:-/tmp}` — the shell fallback idiom (TMPDIR wins where set)
//! - `/var/tmp`, `/private/tmp` — different directories, not bare `/tmp`
//! - `tmpfs`, `tmp_path`, `~/tmp` — not a `/tmp` path at all
//! - code comments and Python docstrings — they describe code; nothing there
//!   reaches a shell or the model (Markdown prose is NOT exempt: docs and
//!   skills are read by both)
//!
//! One line opts out with `no-tmp: ok` on that line or the line directly
//! above it (`# no-tmp: ok` in Python/shell, `<!-- no-tmp: ok -->` in
//! Markdown). `_BASELINE` (see [`default_baseline`]) is a burn-down list, not
//! a policy: fix the file (or mark the lines) and drop the entry. A baseline
//! file gaining hits fails; an entry overstating a file is an advisory until
//! `--strict-baseline` (see [`CheckOptions`]) turns it into a failure.
//!
//! Scope: every first-party `.py .sh .ts .tsx .js .mjs .cjs .md .mdx .txt
//! .yaml .yml .json .toml` file except tests (`tests/`, `tests-js/`,
//! `__tests__/`, `e2e/`, `test_*.py`, `*.test.ts` ...), `evals/`, CI workflows
//! (`.github/`), container build files (`Dockerfile*`, `docker/`), generated
//! lockfiles, and the translated docs mirror (`website/i18n/`).
//!
//! The check is a library: [`check`] maps to the upstream exit codes
//! (0 = clean, 1 = violation) and carries the report text in
//! [`CheckOutput::stdout`]. A CLI wrapper turns the code into the process
//! status exactly like upstream `main`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream matches `/tmp` with
//!   `(?<![\w./~\\-])(?<!:-)/tmp(?![\w-])` via the `re` module. This port
//!   scans for `/tmp` literally and applies the same three guards at the
//!   character level; `\w` is approximated as Unicode alphanumeric plus `_`.
//!   For ASCII payloads — every upstream test — the two are identical.
//! - Upstream finds Python comments with `tokenize` and docstrings with
//!   `ast`; this port implements the same contract (a `#` outside any string
//!   starts the comment; only a module/class/function leading triple-quoted
//!   string is a docstring) with a small single-file scanner, so exotic
//!   encodings and pathological nesting may differ on files the test suite
//!   never covers.
//! - Upstream reads files as UTF-8 with `errors="ignore"`; this port strips a
//!   BOM and decodes lossily. Scanning only looks for ASCII `/tmp`, so the
//!   two never diverge on real sources.
//! - Upstream shells out to `git ls-files` with `encoding="utf-8"`; this
//!   port uses `std::process::Command` with lossy decoding and no timeout —
//!   the output here is NUL-separated paths, so the decoding never diverges
//!   on real repos.
//! - Upstream skips its own script path (`SELF`); here any file named
//!   `check_no_tmp_literals.py` is skipped instead (the Rust file itself is
//!   never scanned: `.rs` is not a scanned suffix).
//! - Upstream defaults the repo root to the script's parent's parent; here
//!   the caller passes `root` explicitly (a seam, not a behavior change).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Opt-out marker: a line containing this, or the line directly above a hit,
/// excuses the hit. PARITY: `MARKER = "no-tmp: ok"`.
pub const MARKER: &str = "no-tmp: ok";

/// Scanned file suffixes. PARITY: `SCAN_SUFFIXES`.
pub const SCAN_SUFFIXES: &[&str] = &[
    ".py", ".sh", ".bash", ".ts", ".tsx", ".js", ".mjs", ".cjs", ".md", ".mdx", ".txt",
    ".yaml", ".yml", ".json", ".toml",
];

/// Directory names pruned at every depth during the tree walk.
/// PARITY: `SKIP_DIRS`.
pub const SKIP_DIRS: &[&str] = &[
    ".git",
    ".venv",
    "venv",
    "node_modules",
    "__pycache__",
    "build",
    "dist",
    ".worktrees",
    "tests",
    "tests-js",
    "__tests__",
    "e2e",
    "evals",
    "docker",
    "MagicMock",
    ".pytest_cache",
    ".ruff_cache",
    ".mypy_cache",
    "coverage",
    "target",
];

/// Generated lockfiles that are never scanned. PARITY: `SKIP_FILE_NAMES`.
pub const SKIP_FILE_NAMES: &[&str] = &[
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "uv.lock",
    "poetry.lock",
];

/// Repo-relative directories pruned from the walk (translated docs mirror and
/// its build output). PARITY: `SKIP_REL_DIRS`.
pub const SKIP_REL_DIRS: &[&str] = &["website/i18n", "website/build", "website/node_modules"];

/// Whole-line comment prefixes by suffix. Python is absent (handled via the
/// tokenizer-exact comment map) and so are prose formats (Markdown is NOT
/// exempt). PARITY: `_LINE_COMMENT_PREFIX`.
pub fn line_comment_prefixes(suffix: &str) -> &'static [&'static str] {
    match suffix {
        ".sh" | ".bash" | ".yaml" | ".yml" | ".toml" => &["#"],
        ".ts" | ".tsx" | ".js" | ".mjs" | ".cjs" => &["//", "/*", "*"],
        _ => &[],
    }
}

/// Inline comment delimiter by suffix (`None` means no comment exemption, as
/// for Markdown). PARITY: `_TRAILING_COMMENT`.
pub fn trailing_comment(suffix: &str) -> Option<&'static str> {
    match suffix {
        ".py" | ".sh" | ".bash" | ".yaml" | ".yml" | ".toml" => Some("#"),
        ".ts" | ".tsx" | ".js" | ".mjs" | ".cjs" => Some("//"),
        _ => None,
    }
}

/// Byte offset of the `/tmp` path token in `line`, or `None`.
///
/// PARITY: `_TMP_TOKEN = (?<![\w./~\\-])(?<!:-)/tmp(?![\w-])` — not glued to
/// a preceding path/word char (`/var/tmp`, `~/tmp`, `a/tmp`), not the
/// `${TMPDIR:-/tmp}` fallback idiom, and not followed by a word char
/// (`/tmpfs`).
pub fn find_tmp_token(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if bytes[i] == b'/'
            && bytes[i + 1] == b't'
            && bytes[i + 2] == b'm'
            && bytes[i + 3] == b'p'
        {
            let prev_ok = match line[..i].chars().last() {
                None => true,
                Some(prev) => {
                    !(prev.is_alphanumeric()
                        || prev == '_'
                        || prev == '.'
                        || prev == '/'
                        || prev == '~'
                        || prev == '\\'
                        || prev == '-')
                }
            };
            let fallback = i >= 2 && bytes[i - 2] == b':' && bytes[i - 1] == b'-';
            let next_ok = match line[i + 4..].chars().next() {
                None => true,
                Some(next) => !(next.is_alphanumeric() || next == '_' || next == '-'),
            };
            if prev_ok && !fallback && next_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn triple_opens(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("\"\"\"") || trimmed.starts_with("'''") {
        return true;
    }
    let bytes = trimmed.as_bytes();
    let mut prefix = 0;
    while prefix < bytes.len()
        && matches!(
            bytes[prefix],
            b'r' | b'R' | b'u' | b'U' | b'b' | b'B' | b'f' | b'F'
        )
    {
        prefix += 1;
    }
    if prefix > 0 && prefix <= 3 {
        let rest = &trimmed[prefix..];
        return rest.starts_with("\"\"\"") || rest.starts_with("'''");
    }
    false
}

/// Line number (1-based) -> byte column where a `#` comment starts, plus the
/// set of 1-based lines inside module/class/function docstrings.
///
/// PARITY: `_python_comment_and_docstring_spans` — comments come from the
/// tokenizer (a `#` inside a string is not a comment) and docstrings from the
/// AST (only a leading string constant of a module, class, or function).
/// Module docstrings allow leading blank/comment lines; decorated definitions
/// resolve to their `def`/`class` line exactly like upstream.
pub fn python_comment_and_docstring_spans(
    text: &str,
) -> (HashMap<usize, usize>, HashSet<usize>) {
    let lines: Vec<&str> = text.lines().collect();
    let mut comments: HashMap<usize, usize> = HashMap::new();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut in_triple: Option<(u8, usize)> = None;
    for (idx, line) in lines.iter().enumerate() {
        let lineno = idx + 1;
        let bytes = line.as_bytes();
        let mut i = 0;
        if let Some((quote, start)) = in_triple {
            let mut close_at: Option<usize> = None;
            let mut j = 0;
            while j + 3 <= bytes.len() {
                if bytes[j] == quote && bytes[j + 1] == quote && bytes[j + 2] == quote {
                    close_at = Some(j);
                    break;
                }
                j += 1;
            }
            match close_at {
                None => continue,
                Some(pos) => {
                    spans.push((start, lineno));
                    in_triple = None;
                    i = pos + 3;
                }
            }
        }
        while i < bytes.len() {
            if i + 3 <= bytes.len()
                && ((bytes[i] == b'"' && bytes[i + 1] == b'"' && bytes[i + 2] == b'"')
                    || (bytes[i] == b'\'' && bytes[i + 1] == b'\'' && bytes[i + 2] == b'\''))
            {
                let quote = bytes[i];
                let mut close_at: Option<usize> = None;
                let mut k = i + 3;
                while k + 3 <= bytes.len() {
                    if bytes[k] == quote && bytes[k + 1] == quote && bytes[k + 2] == quote {
                        close_at = Some(k);
                        break;
                    }
                    k += 1;
                }
                match close_at {
                    Some(pos) => {
                        spans.push((lineno, lineno));
                        i = pos + 3;
                    }
                    None => {
                        in_triple = Some((quote, lineno));
                        break;
                    }
                }
                continue;
            }
            let byte = bytes[i];
            if byte == b'"' || byte == b'\'' {
                i += 1;
                while i < bytes.len() && bytes[i] != byte {
                    if bytes[i] == b'\\' {
                        i += 1;
                        if i >= bytes.len() {
                            break;
                        }
                    }
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
                continue;
            }
            if byte == b'#' {
                comments.insert(lineno, i);
                break;
            }
            i += 1;
        }
    }

    let span_starting_at = |lineno: usize| -> Option<(usize, usize)> {
        spans.iter().find(|(start, _)| *start == lineno).copied()
    };
    let inside_triple = |lineno: usize| -> bool {
        spans
            .iter()
            .any(|(start, end)| lineno > *start && lineno <= *end)
    };

    let mut doc_lines: HashSet<usize> = HashSet::new();
    let mut first = 0;
    while first < lines.len() {
        let trimmed = lines[first].trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            first += 1;
        } else {
            break;
        }
    }
    if first < lines.len() && triple_opens(lines[first]) {
        if let Some((start, end)) = span_starting_at(first + 1) {
            for lineno in start..=end {
                doc_lines.insert(lineno);
            }
        }
    }
    for (idx, line) in lines.iter().enumerate() {
        let lineno = idx + 1;
        if inside_triple(lineno) {
            continue;
        }
        let trimmed = line.trim_start();
        let is_def = trimmed.starts_with("def ")
            || trimmed.starts_with("def\t")
            || trimmed.starts_with("async def ")
            || trimmed.starts_with("async def\t")
            || trimmed.starts_with("class ")
            || trimmed.starts_with("class\t");
        if !is_def {
            continue;
        }
        let mut next = idx + 1;
        while next < lines.len() {
            let candidate = lines[next].trim();
            if candidate.is_empty() || candidate.starts_with('#') {
                next += 1;
            } else {
                break;
            }
        }
        if next < lines.len() && triple_opens(lines[next]) {
            if let Some((start, end)) = span_starting_at(next + 1) {
                for lineno in start..=end {
                    doc_lines.insert(lineno);
                }
            }
        }
    }
    (comments, doc_lines)
}

/// `(lineno, line)` for every line carrying a `/tmp` hit.
///
/// PARITY: `_iter_lines_with_hits` — a line holding the marker, the line
/// directly below a marked line, a docstring line, a whole-line comment, or a
/// hit inside a trailing comment (tokenizer-exact for `.py`, "no string
/// literal before the delimiter" otherwise) is not yielded.
pub fn iter_lines_with_hits(text: &str, suffix: &str) -> Vec<(usize, String)> {
    let (comments, doc_lines) = if suffix == ".py" {
        python_comment_and_docstring_spans(text)
    } else {
        (HashMap::new(), HashSet::new())
    };
    let prefixes = line_comment_prefixes(suffix);
    let trailing = trailing_comment(suffix);
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut prev_marked = false;
    for (idx, line) in text.lines().enumerate() {
        let lineno = idx + 1;
        let marked = line.contains(MARKER);
        if let Some(pos) = find_tmp_token(line) {
            if !marked && !prev_marked && !doc_lines.contains(&lineno) {
                let stripped = line.trim_start();
                if !prefixes.iter().any(|prefix| stripped.starts_with(*prefix)) {
                    let mut exempt = false;
                    if suffix == ".py" {
                        if let Some(col) = comments.get(&lineno) {
                            if pos >= *col {
                                exempt = true;
                            }
                        }
                    } else if let Some(delimiter) = trailing {
                        if let Some(cut) = line.find(delimiter) {
                            if cut < pos
                                && !line[..cut]
                                    .chars()
                                    .any(|c| c == '"' || c == '\'' || c == '`')
                            {
                                exempt = true;
                            }
                        }
                    }
                    if !exempt {
                        out.push((lineno, line.to_string()));
                    }
                }
            }
        }
        prev_marked = marked;
    }
    out
}

fn suffix_of(path: &Path) -> String {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) => format!(".{ext}"),
        None => String::new(),
    }
}

/// True when `path` is never scanned: the upstream script itself, an
/// unscanned suffix, a generated lockfile, or a test/fixture/build filename.
///
/// PARITY: `_skip_file` (test globs, `conftest.py`, `Dockerfile*`, and the
/// self-skip).
pub fn skip_file(path: &Path) -> bool {
    let name = match path.file_name().and_then(|name| name.to_str()) {
        Some(name) => name,
        None => return true,
    };
    if name == "check_no_tmp_literals.py" {
        return true;
    }
    let suffix = suffix_of(path);
    if !SCAN_SUFFIXES.contains(&suffix.as_str()) {
        return true;
    }
    if SKIP_FILE_NAMES.contains(&name) {
        return true;
    }
    if name == "conftest.py" {
        return true;
    }
    if name.starts_with("test_") && name.ends_with(".py") {
        return true;
    }
    if name.ends_with("_test.py") {
        return true;
    }
    if name == "Dockerfile" || name.starts_with("Dockerfile.") {
        return true;
    }
    for ext in ["ts", "tsx", "js", "mjs", "cjs"] {
        let test_pat = format!(".test.{ext}");
        let spec_pat = format!(".spec.{ext}");
        if name.ends_with(test_pat.as_str()) || name.ends_with(spec_pat.as_str()) {
            return true;
        }
    }
    false
}

/// Repo-absolute paths ignored via `.gitignore` (runner artifacts such as
/// `test_durations.json` are build products, not sources). Empty when `root`
/// is not a git checkout. PARITY: `_git_ignored`.
pub fn git_ignored(root: &Path) -> HashSet<PathBuf> {
    let mut ignored: HashSet<PathBuf> = HashSet::new();
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "-z",
        ])
        .stdin(std::process::Stdio::null())
        .output();
    let output = match output {
        Ok(output) => output,
        Err(_) => return ignored,
    };
    if !output.status.success() {
        return ignored;
    }
    for part in output.stdout.split(|byte| *byte == 0) {
        if part.is_empty() {
            continue;
        }
        let rel = String::from_utf8_lossy(part);
        ignored.insert(root.join(&*rel));
    }
    ignored
}

/// Every scannable file under `root`, sorted. Prunes [`SKIP_DIRS`] at every
/// depth, `.github` directly under the root, [`SKIP_REL_DIRS`], git-ignored
/// paths, and [`skip_file`]. PARITY: `iter_files`.
pub fn iter_files(root: &Path) -> Vec<PathBuf> {
    let ignored = git_ignored(root);
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        let mut subdirs: Vec<PathBuf> = Vec::new();
        let mut files: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let file_type = match std::fs::symlink_metadata(&path) {
                Ok(meta) => meta.file_type(),
                Err(_) => continue,
            };
            if file_type.is_dir() && !file_type.is_symlink() {
                subdirs.push(path);
            } else {
                files.push(path);
            }
        }
        subdirs.sort();
        files.sort();
        for path in subdirs {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if SKIP_DIRS.contains(&name) {
                continue;
            }
            if dir.as_path() == root && name == ".github" {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_forward = rel.to_string_lossy().replace('\\', "/");
                if SKIP_REL_DIRS.contains(&rel_forward.as_str()) {
                    continue;
                }
            }
            stack.push(path);
        }
        for path in files {
            if ignored.contains(&path) {
                continue;
            }
            if skip_file(&path) {
                continue;
            }
            out.push(path);
        }
    }
    out.sort();
    out
}

fn read_repo_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let body = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        &bytes[..]
    };
    Some(String::from_utf8_lossy(body).into_owned())
}

fn repo_rel(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

fn scan_one(
    hits: &mut BTreeMap<String, Vec<(usize, String)>>,
    root: &Path,
    path: &Path,
) {
    let suffix = suffix_of(path);
    let text = match read_repo_text(path) {
        Some(text) => text,
        None => return,
    };
    let found = iter_lines_with_hits(&text, &suffix);
    if !found.is_empty() {
        hits.insert(repo_rel(root, path), found);
    }
}

/// Repo-relative POSIX path -> `[(lineno, line)]` for files with a hit.
/// `None` scans the whole tree; `Some` checks exactly those paths (still
/// honoring [`skip_file`], like upstream). PARITY: `scan`.
pub fn scan(root: &Path, paths: Option<&[PathBuf]>) -> BTreeMap<String, Vec<(usize, String)>> {
    let mut hits: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    match paths {
        Some(list) => {
            for path in list {
                if skip_file(path) {
                    continue;
                }
                scan_one(&mut hits, root, path);
            }
        }
        None => {
            for path in iter_files(root) {
                scan_one(&mut hits, root, &path);
            }
        }
    }
    hits
}

/// Files that already carried literals when the check landed, with their hit
/// counts. A burn-down list, not a policy: fix or mark, then delete the
/// entry. PARITY: `_BASELINE`.
pub fn default_baseline() -> HashMap<String, usize> {
    HashMap::from([(
        "website/docs/getting-started/nix-setup.md".to_string(),
        1,
    )])
}

/// Render a `_BASELINE` literal for the current hits. PARITY: `_format_baseline`.
pub fn format_baseline(hits: &BTreeMap<String, Vec<(usize, String)>>) -> String {
    let mut out = String::from("_BASELINE: dict[str, int] = {\n");
    for (rel, found) in hits {
        out.push_str(&format!("    \"{rel}\": {},\n", found.len()));
    }
    out.push('}');
    out
}

/// CLI-equivalent options. PARITY: the `argparse` flags of upstream `main`.
#[derive(Debug, Clone, Default)]
pub struct CheckOptions {
    /// Files to check (default: the whole tree). Ignores the baseline.
    pub paths: Vec<PathBuf>,
    /// Ignore the baseline and report every hit (burn-down view).
    pub all: bool,
    /// Print a `_BASELINE` literal for the current tree instead of judging.
    pub print_baseline: bool,
    /// Fail on stale/overstated baseline entries too.
    pub strict_baseline: bool,
}

/// Exit code plus the exact stdout text the CLI wrapper prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutput {
    pub exit_code: i32,
    pub stdout: String,
}

/// Judge the tree (or `options.paths`) against `baseline`.
///
/// PARITY: upstream `main` — `--print-baseline` prints the regenerated
/// literal and exits 0; otherwise hits at or under the baseline pass (fewer
/// than listed is an advisory), baseline entries with no file are advisories,
/// `--strict-baseline` promotes advisories to failures, and `--all`/explicit
/// paths ignore the baseline. Exit 1 on any violation, 0 when clean.
pub fn check(
    root: &Path,
    options: &CheckOptions,
    baseline: &HashMap<String, usize>,
) -> CheckOutput {
    let selected: Option<&[PathBuf]> = if options.paths.is_empty() {
        None
    } else {
        Some(&options.paths)
    };
    let hits = scan(root, selected);
    if options.print_baseline {
        return CheckOutput {
            exit_code: 0,
            stdout: format!("{}\n", format_baseline(&hits)),
        };
    }
    let empty: HashMap<String, usize> = HashMap::new();
    let active: &HashMap<String, usize> = if options.all || !options.paths.is_empty() {
        &empty
    } else {
        baseline
    };
    let mut problems: Vec<String> = Vec::new();
    let mut advisories: Vec<String> = Vec::new();
    let mut total: usize = 0;
    for (rel, found) in &hits {
        if let Some(allowed) = active.get(rel) {
            if found.len() <= *allowed {
                if found.len() < *allowed {
                    advisories.push(format!(
                        "{rel}: {} literal /tmp path(s) left, _BASELINE says {allowed}",
                        found.len()
                    ));
                }
                continue;
            }
        }
        for (lineno, line) in found {
            total += 1;
            let snippet: String = line.trim().chars().take(160).collect();
            problems.push(format!("{rel}:{lineno}: {snippet}"));
        }
    }
    let mut baseline_keys: Vec<&String> = active.keys().collect();
    baseline_keys.sort();
    for rel in baseline_keys {
        if !hits.contains_key(rel) {
            advisories.push(format!("{rel}: listed in _BASELINE but clean (or gone)"));
        }
    }
    let mut stdout = String::new();
    if !advisories.is_empty() {
        stdout.push_str("advisory — _BASELINE in scripts/check_no_tmp_literals.py is stale; regenerate it with --print-baseline (fewer hits than listed is progress, not a failure):\n");
        for advisory in &advisories {
            stdout.push_str(&format!("  {advisory}\n"));
        }
    }
    if options.strict_baseline && !advisories.is_empty() {
        problems.extend(advisories.clone());
    }
    if problems.is_empty() {
        stdout.push_str("no literal /tmp paths outside the baseline\n");
        return CheckOutput {
            exit_code: 0,
            stdout,
        };
    }
    for problem in &problems {
        stdout.push_str(problem);
        stdout.push('\n');
    }
    stdout.push('\n');
    stdout.push_str(&format!(
        "{total} literal /tmp path(s) flagged. Resolve scratch space through hermes_constants.get_scratch_dir() (or $TMPDIR / tempfile, which Hermes points there), tell the model to do the same in skills and prompts, or mark a deliberate line with `{MARKER} — <why>` (same line or the line above). See scripts/check_no_tmp_literals.py.\n"
    ));
    CheckOutput {
        exit_code: 1,
        stdout,
    }
}
