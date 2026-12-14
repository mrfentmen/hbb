//! Config-yaml writer guard, ported from
//! `scripts/check_config_yaml_writers.py` @ a6d60ed (125 LOC).
//!
//! Upstream fails when a `config.yaml` is written by anything but the
//! comment-preserving writer (`hermes_cli.config::atomic_config_write` /
//! `atomic_config_replace` → `utils::atomic_roundtrip_yaml_save`). A PyYAML
//! dump of a config path re-serialises the parsed dict and destroys user
//! comments (the #92554 class). This module is the observable rule set:
//! which trees are scanned, which call shapes flag, the suppression marker,
//! and the exit-code contract.
//!
//! PARITY: default trees, allowed file, dumper names, config-path and
//! config-module patterns, suppression marker, problem-message shape, and
//! the missing-target (2) / problems (1) / ok (0) exit codes.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Upstream parses Python with `ast` and inspects `Call` nodes with
//!   `get_source_segment`. There is no Python parser in `std` and no new
//!   dependency is allowed here, so this is a line-oriented scan: each
//!   physical line is one candidate call site, trailing `#` comments are
//!   stripped string-aware, and the first argument is extracted with a
//!   paren-depth walk. A dump whose callee and `(` split across lines, or
//!   whose first argument sits two or more lines below the call, is missed
//!   (upstream sees it). The checked-in tree keeps writer calls on one line;
//!   a one-line lookahead covers `name(` at end of line.
//! - `#` inside a triple-quoted string truncates the line (single/double
//!   quotes only are tracked). Prose mentioning `dump(` inside a docstring
//!   can flag; the guard is fail-closed, so a false positive costs a
//!   suppression marker, not a lost comment.
//! - `original_path()` move-table lookup is identity here: at this pin
//!   `utils/files.py` and every `hermes_cli/config*.py` map to themselves,
//!   so `is_config_module` matches the rel path directly.
//! - Upstream `scan_file` raises on unreadable / non-UTF8 files (only
//!   `SyntaxError` is caught). `scan_file_path` returns no findings on
//!   read or UTF-8 failure (total, fail-open); guarded trees are UTF-8.
//! - Upstream `main` prints to stderr/stdout. `evaluate` returns the exit
//!   code plus the same texts without I/O, so tests assert without
//!   capturing streams.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// Trees scanned when no explicit paths are given.
///
/// PARITY: `DEFAULT_TREES` (upstream lines 34-35), order preserved.
pub const DEFAULT_TREES: &[&str] = &[
    "hermes_cli",
    "agent",
    "gateway",
    "tui_gateway",
    "cron",
    "plugins",
    "tools",
    "browser",
    "speech",
    "approval",
    "bots",
    "terminal_backends",
    "cli.py",
    "utils",
];

/// Suppression marker: a true false positive carries this on the call's line.
///
/// PARITY: `SUPPRESS = "# config-writer: ok"` (upstream line 41).
pub const SUPPRESS_MARKER: &str = "# config-writer: ok";

/// The on-disk primitive the config writer wraps; never flagged.
///
/// PARITY: `ALLOWED_FILES = {ROOT / "utils/files.py"}` (upstream line 36).
pub const ALLOWED_REL_PATH: &str = "utils/files.py";

/// Header printed when problems are found.
///
/// PARITY: upstream `main` line 116.
pub const PROBLEMS_HEADER: &str =
    "config.yaml must only be written through the comment-preserving writer:";

/// Trailing seam note on every problem line.
///
/// PARITY: `" — route it through the hermes_cli.config writer seam"`.
pub const SEAM_NOTE: &str = "route it through the hermes_cli.config writer seam";

/// Dumper names. `atomic_yaml_write` always counts; `safe_dump` counts with
/// or without a receiver; `dump` counts only on a yaml receiver.
///
/// PARITY: `DUMPERS` + `_is_yaml_dump` (upstream lines 37, 52-60).
pub const DUMPER_NAMES: &[&str] = &["atomic_yaml_write", "safe_dump", "dump"];

static CONFIG_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"config_path|cfg_path|config\.yaml|get_config_path\(\)|_active_config_path\(\)|\blive_path\b",
    )
    .expect("config path re")
});

static CONFIG_MODULE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^hermes_cli/config(_[a-z_]+)?\.py$").expect("config module re")
});

static DUMP_CALL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?P<func>(?:[A-Za-z_][A-Za-z0-9_]*\.)*(?:atomic_yaml_write|safe_dump|dump))\s*\(",
    )
    .expect("dump call re")
});

static WRITE_TEXT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\.write_text\s*\(").expect("write text re"));

/// `true` when `rel` (posix, root-relative) is inside the config system:
/// `hermes_cli/config.py` or `hermes_cli/config_*.py`.
///
/// PARITY: `in_config_module` via `CONFIG_MODULE_RE` on `original_path(rel)`.
pub fn is_config_module(rel_posix: &str) -> bool {
    CONFIG_MODULE_RE.is_match(rel_posix)
}

/// `true` for the on-disk primitive itself, which is never flagged.
pub fn is_allowed_file(rel_posix: &str) -> bool {
    rel_posix == ALLOWED_REL_PATH || rel_posix.ends_with("/utils/files.py")
}

/// `true` when the expression names a config path.
///
/// PARITY: `CONFIG_PATH_RE` (upstream lines 38-39).
pub fn config_path_matches(expr: &str) -> bool {
    CONFIG_PATH_RE.is_match(expr)
}

/// Upstream problem-line shape: `{rel}:{lineno}: {why} — {SEAM_NOTE}`.
pub fn format_problem(rel: &str, lineno: usize, why: &str) -> String {
    format!("{rel}:{lineno}: {why} — {SEAM_NOTE}")
}

/// `{target} does not exist: ...` text for a moved scan root.
///
/// PARITY: upstream `main` line 108.
pub fn missing_message(target: &Path) -> String {
    format!(
        "{} does not exist: a scan target that moved would be skipped in silence",
        target.display()
    )
}

/// `check_config_yaml_writers: OK ({n} files)` stdout text.
///
/// PARITY: upstream `main` line 120.
pub fn ok_message(file_count: usize) -> String {
    format!("check_config_yaml_writers: OK ({file_count} files)")
}

/// Code part of a line: cut at the first `#` outside single/double quotes.
/// Triple-quoted strings are not tracked (documented divergence).
fn code_without_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && (in_single || in_double) {
            escaped = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if ch == '#' && !in_single && !in_double {
            return &line[..i];
        }
    }
    line
}

/// First argument of a call starting after its opening `(`: scan with paren
/// depth (string-aware for `'`/`"` with backslash escapes) until the comma
/// at depth 1 or the paren that closes to depth 0.
fn extract_first_arg(after_paren: &str) -> String {
    let mut depth = 1i32;
    let mut out = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for ch in after_paren.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && (in_single || in_double) {
            out.push(ch);
            escaped = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            out.push(ch);
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            out.push(ch);
            continue;
        }
        if in_single || in_double {
            out.push(ch);
            continue;
        }
        match ch {
            '(' | '[' | '{' => {
                depth += 1;
                out.push(ch);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                if depth <= 0 {
                    break;
                }
                out.push(ch);
            }
            ',' if depth == 1 => break,
            _ => out.push(ch),
        }
    }
    out.trim().to_string()
}

/// Split a dotted callee into (receiver, name): `yaml.safe_dump` gives
/// (`yaml`, `safe_dump`); bare `dump` gives (``, `dump`).
fn split_callee(func: &str) -> (&str, &str) {
    match func.rfind('.') {
        Some(i) => (&func[..i], &func[i + 1..]),
        None => ("", func),
    }
}

/// Upstream `_is_yaml_dump`: `atomic_yaml_write` always; `safe_dump` with
/// or without a receiver; `dump` only on a receiver containing "yaml".
fn is_yaml_dump_call(func: &str) -> bool {
    let (receiver, name) = split_callee(func);
    if name == "atomic_yaml_write" {
        return true;
    }
    if name == "safe_dump" {
        return true;
    }
    if name == "dump" {
        return receiver.to_lowercase().contains("yaml");
    }
    false
}

/// Scan one source text. Returns formatted problem lines (upstream
/// `scan_file` return shape). `rel` is the posix root-relative path used
/// for config-module detection and message prefixes.
pub fn scan_source(rel: &str, src: &str) -> Vec<String> {
    let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
    let in_config_module = is_config_module(rel);
    let lines: Vec<&str> = src.lines().collect();
    let mut problems = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let lineno = idx + 1;
        if line.contains(SUPPRESS_MARKER) {
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            continue;
        }
        let code = code_without_comment(line);
        if code.trim().is_empty() {
            continue;
        }
        for m in DUMP_CALL_RE.find_iter(code) {
            let func = m
                .as_str()
                .trim_end_matches(|c: char| c == '(' || c.is_whitespace());
            let func = func.trim_end();
            if !is_yaml_dump_call(func) {
                continue;
            }
            if in_config_module {
                problems.push(format_problem(
                    rel,
                    lineno,
                    "PyYAML dump inside the config system",
                ));
                continue;
            }
            let mut first = extract_first_arg(&code[m.end()..]);
            if first.is_empty() && idx + 1 < lines.len() {
                let next_code = code_without_comment(lines[idx + 1]);
                if !next_code.contains(SUPPRESS_MARKER) {
                    first = extract_first_arg(next_code);
                }
            }
            if !first.is_empty() && config_path_matches(&first) {
                problems.push(format_problem(
                    rel,
                    lineno,
                    &format!("PyYAML dump of a config path ({first})"),
                ));
            }
        }
        for m in WRITE_TEXT_RE.find_iter(code) {
            let rest = &code[m.start()..];
            if !rest.contains("dump(") {
                continue;
            }
            let prefix = code[..m.start()].trim_end();
            let candidate = prefix.rsplit(';').next().unwrap_or("").trim();
            if !config_path_matches(candidate) {
                continue;
            }
            let mut display = candidate.rsplit('=').next().unwrap_or("").trim();
            display = display.strip_prefix("return ").unwrap_or(display).trim();
            if display.is_empty() {
                display = candidate;
            }
            problems.push(format_problem(
                rel,
                lineno,
                &format!("write_text of a YAML dump onto a config path ({display})"),
            ));
        }
    }
    problems
}

/// Read `path` under `root` and scan it. Unreadable / non-UTF8 files yield
/// no findings (documented fail-open divergence); allowed files are skipped.
pub fn scan_file_path(root: &Path, path: &Path) -> Vec<String> {
    let rel = path
        .strip_prefix(root)
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));
    if is_allowed_file(&rel) {
        return Vec::new();
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    let start = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    let src = match String::from_utf8(bytes[start..].to_vec()) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    scan_source(&rel, &src)
}

fn collect_py_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "node_modules") {
                continue;
            }
            collect_py_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "py") {
            out.push(path);
        }
    }
}

/// Outcome of `evaluate`: the upstream exit-code contract without I/O.
///
/// - `2` when a scan target does not exist (moved tree would scan silent).
/// - `1` when findings exist.
/// - `0` when every collected file is clean.
pub struct Evaluation {
    pub exit_code: i32,
    pub files_checked: usize,
    pub problems: Vec<String>,
    pub missing: Option<PathBuf>,
}

/// Mirror of upstream `main(argv)` over `root`: collect `argv` (or
/// `DEFAULT_TREES` when empty), scan each `.py` file, skip the allowed
/// primitive, and return the exit code with its texts.
pub fn evaluate(root: &Path, argv: &[String]) -> Evaluation {
    let requested: Vec<String> = if argv.is_empty() {
        DEFAULT_TREES.iter().map(|s| s.to_string()).collect()
    } else {
        argv.to_vec()
    };
    let mut files: Vec<PathBuf> = Vec::new();
    for t in &requested {
        let target = root.join(t);
        if target.is_dir() {
            collect_py_files(&target, &mut files);
        } else if target.is_file() && target.extension().is_some_and(|e| e == "py") {
            files.push(target);
        } else if !target.exists() {
            return Evaluation {
                exit_code: 2,
                files_checked: 0,
                problems: Vec::new(),
                missing: Some(target),
            };
        }
    }
    files.sort();
    files.dedup();
    let count = files.len();
    let mut problems = Vec::new();
    for f in &files {
        problems.extend(scan_file_path(root, f));
    }
    let exit_code = if problems.is_empty() { 0 } else { 1 };
    Evaluation {
        exit_code,
        files_checked: count,
        problems,
        missing: None,
    }
}
