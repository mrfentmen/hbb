//! Fail when a tracked Dockerfile pipes a download into an extractor or interpreter.
//!
//! PARITY: `scripts/ci/check_dockerfile_downloads.py` @ `a6d60ed` (97 LOC).
//!
//! Upstream guards every tracked Dockerfile against `curl URL | tar -x`
//! (or `| sh`): fetched bytes must land in a file, be verified against a
//! committed digest (`sha256sum -c`), and only then be extracted. Lines are
//! joined the way BuildKit parses them (backslash continuations, dropping
//! comment lines and blank lines inside a continuation), so a split
//! `curl ... \` / `| tar` is still caught; `| /bin/tar` counts as `| tar`.
//!
//! Exit codes: 0 = clean, 1 = streamed download found (`file:line` printed),
//! 2 = git error.
//!
//! DIVERGENCES:
//! - Default root: Python defaults to the script's grandparent (repo root).
//!   Rust has no script location; [`DEFAULT_ROOT_HINT`] documents the
//!   convention and callers pass an explicit root (CLI default: current dir).
//! - `git ls-files` timeout (120s upstream) has no `std` counterpart; no
//!   timeout is enforced. A hung git blocks like any child process.
//! - Non-UTF8 bytes decode with replacement (`from_utf8_lossy`), matching
//!   upstream `errors="replace"`; undecodable paths cannot round-trip
//!   exactly (upstream `surrogateescape`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use regex::Regex;

/// Pathspecs passed to `git ls-files`, in upstream order.
pub const DOCKERFILE_PATTERNS: [&str; 4] = [
    "Dockerfile",
    "*.Dockerfile",
    "**/Dockerfile",
    "**/*.Dockerfile",
];

/// Exit codes mirroring upstream `main` return values.
pub const EXIT_CLEAN: i32 = 0;
pub const EXIT_STREAMED_FOUND: i32 = 1;
pub const EXIT_GIT_ERROR: i32 = 2;

/// Message printed when no offender exists.
pub const CLEAN_MESSAGE: &str = "No Dockerfile pipes a download into an extractor or interpreter.";
/// Header printed before the `  file:line` list.
pub const FOUND_HEADER: &str =
    "Downloads piped straight into an extractor or interpreter (no integrity check):";
/// Footer printed after the offender list.
pub const FOUND_FOOTER: &str =
    "Fetch to a file, verify it against a committed sha256 (sha256sum -c), then extract.";

/// Where Python's default `--root` points (script's grandparent).
pub const DEFAULT_ROOT_HINT: &str = "pass the repository root explicitly; CLI default is `.`";

static STREAMED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:curl|wget)\b[^|;&]*\|\s*(?:sudo\s+)?(?:\S*/)?(?:tar|bsdtar|unzip|gunzip|gzip|xz|zstd|bzip2|sh|bash|dash|zsh|python3?|perl|node)\b",
    )
    .expect("check_dockerfile_downloads: streamed pattern must compile")
});

/// `(first physical line number, joined text)` for each
/// continuation-joined line, mirroring upstream `_logical_lines`.
pub fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut joined: Vec<(usize, String)> = Vec::new();
    let mut start: usize = 0;
    let mut parts: Vec<String> = Vec::new();
    for (lineno, line) in text.lines().enumerate().map(|(i, l)| (i + 1, l)) {
        if line.trim_start().starts_with('#') || (!parts.is_empty() && line.trim().is_empty()) {
            continue;
        }
        if parts.is_empty() {
            start = lineno;
        }
        let stripped = line.trim_end();
        if let Some(prefix) = stripped.strip_suffix('\\') {
            parts.push(prefix.to_string());
            continue;
        }
        parts.push(line.to_string());
        joined.push((start, parts.join(" ")));
        parts.clear();
    }
    if !parts.is_empty() {
        joined.push((start, parts.join(" ")));
    }
    joined
}

/// True when a joined logical line streams a download into an extractor
/// or interpreter. Mirrors `_STREAMED.search`.
pub fn is_streamed_line(line: &str) -> bool {
    STREAMED.is_match(line)
}

/// Decode Dockerfile bytes like upstream
/// (`utf-8-sig` + `errors="replace"`): strip one UTF-8 BOM, lossy-decode.
pub fn decode_dockerfile_bytes(raw: &[u8]) -> String {
    let bytes = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    String::from_utf8_lossy(bytes).into_owned()
}

/// Offenders for in-memory `(rel, text)` files, without git.
/// Each hit is `"{rel}:{first_line}"`. Pure helper for tests and callers
/// that already resolved the file list; [`offenders`] is the git-backed path.
pub fn find_offenders(files: &[(&str, &str)]) -> Vec<String> {
    let mut found = Vec::new();
    for (rel, text) in files {
        for (lineno, line) in logical_lines(text) {
            if is_streamed_line(&line) {
                found.push(format!("{rel}:{lineno}"));
            }
        }
    }
    found
}

/// Tracked Dockerfiles via `git ls-files -z -- <patterns>`, sorted and
/// deduplicated. `Err` carries the trimmed git stderr, like the
/// `RuntimeError` upstream raises.
pub fn tracked_dockerfiles(root: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .arg("ls-files")
        .arg("-z")
        .arg("--")
        .args(DOCKERFILE_PATTERNS)
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(detail.trim().to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut files: Vec<String> = text
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    files.sort();
    files.dedup();
    Ok(files)
}

/// `"{rel}:{line}"` offenders for every tracked Dockerfile under `root`.
/// Mirrors upstream `offenders`.
pub fn offenders(root: &Path) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for rel in tracked_dockerfiles(root)? {
        let path = root.join(&rel);
        if !path.is_file() {
            continue;
        }
        let raw = match std::fs::read(&path) {
            Ok(raw) => raw,
            Err(_) => continue,
        };
        let text = decode_dockerfile_bytes(&raw);
        for (lineno, line) in logical_lines(&text) {
            if is_streamed_line(&line) {
                found.push(format!("{rel}:{lineno}"));
            }
        }
    }
    Ok(found)
}

/// Outcome of [`check`]: exit code plus the exact stdout/stderr text
/// upstream `main` prints (each ending with `\n` when non-empty).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Full `main` behavior for an explicit root: 0 = clean, 1 = streamed
/// download found, 2 = git error.
pub fn check(root: &Path) -> CheckOutcome {
    match offenders(root) {
        Err(detail) => CheckOutcome {
            code: EXIT_GIT_ERROR,
            stdout: String::new(),
            stderr: format!("check_dockerfile_downloads: git failed: {detail}\n"),
        },
        Ok(found) if found.is_empty() => CheckOutcome {
            code: EXIT_CLEAN,
            stdout: format!("{CLEAN_MESSAGE}\n"),
            stderr: String::new(),
        },
        Ok(found) => {
            let mut stdout = String::from(FOUND_HEADER);
            stdout.push('\n');
            for where_ in &found {
                stdout.push_str("  ");
                stdout.push_str(where_);
                stdout.push('\n');
            }
            stdout.push_str(FOUND_FOOTER);
            stdout.push('\n');
            CheckOutcome {
                code: EXIT_STREAMED_FOUND,
                stdout,
                stderr: String::new(),
            }
        }
    }
}

/// Resolve `--root DIR` from argv (`--root DIR` or `--root=DIR`);
/// defaults to the current directory. Upstream defaults to the repo root
/// derived from the script path (see [`DEFAULT_ROOT_HINT`]).
pub fn parse_root(argv: &[String]) -> PathBuf {
    let mut i = 0;
    while i < argv.len() {
        let arg = argv[i].as_str();
        if let Some(rest) = arg.strip_prefix("--root=") {
            if !rest.is_empty() {
                return PathBuf::from(rest);
            }
        } else if arg == "--root" && i + 1 < argv.len() {
            return PathBuf::from(&argv[i + 1]);
        }
        i += 1;
    }
    PathBuf::from(".")
}
