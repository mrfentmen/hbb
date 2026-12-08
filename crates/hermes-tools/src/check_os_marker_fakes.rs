//! Unmarked-macOS-fake guard, ported from
//! `scripts/ci/check_os_marker_fakes.py` @ a6d60ed (122 LOC).
//!
//! Inventory key `scripts.ci.check_os_marker_fakes` maps to this module name
//! verbatim (leaf name `check_os_marker_fakes`); no sibling claims it.
//! The OS lanes are marker-driven: a test file that makes the interpreter
//! believe it is on macOS (`is_macos` patched to `True`, `sys.platform` set
//! to `"darwin"`, `platform.system` patched to `"Darwin"`) but carries no
//! `@pytest.mark.platforms("macos")` is invisible to the macOS lane. This
//! module flags those files; `tests/AGENTS.md` § "Don't fake the host OS" is
//! the rule.
//!
//! DIVERGENCES:
//! - Upstream walks with `os.walk` and resolves with `Path.resolve`; here the
//!   walk is a `std::fs::read_dir` stack and resolution is
//!   `std::fs::canonicalize` with an absolutize fallback. Relative keys are
//!   still repo-relative `as_posix` strings in sorted (`BTreeMap`) order.
//! - Upstream reads with `utf-8-sig, errors=replace`; here bytes are read,
//!   a leading BOM is stripped, and `String::from_utf8_lossy` replaces
//!   invalid sequences. Same fail-open trade.
//! - `_BASELINE` is empty upstream and stays empty here; stale-entry logic is
//!   kept so a future entry burns down the same way.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;

/// Marker a file must carry to fake macOS honestly.
pub const MARKER: &str = r#"platforms("macos")"#;

/// Per-line opt-out; the `#` comment on that line must contain this.
pub const OPT_OUT: &str = "os-marker: ok";

/// Files that faked macOS before the check existed. Burn-down list, never
/// extended; empty since the check landed (#111866).
pub const BASELINE: &[&str] = &[];

static MARKER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"platforms\(\s*[^)]*?"[^")]*\bmacos\b[^")]*""#).expect("marker re")
});

static FAKE_RES: Lazy<Vec<Regex>> = Lazy::new(|| {
    [
        r"\bis_macos\b.*(?:lambda[^:]*:\s*True|return_value\s*=\s*True|,\s*True\b)",
        r"\bis_macos\.return_value\s*=\s*True\b",
        r"\bplatform[\"']?\s*,\s*[\"']darwin[\"']",
        r"\.platform\s*=\s*[\"']darwin[\"']",
        r"\bplatform\.system\b.*(?:lambda[^:]*:|return_value\s*=)\s*[\"']Darwin[\"']",
    ]
    .into_iter()
    .map(|p| Regex::new(p).expect("fake re"))
    .collect()
});

/// Strip the `#` comment the way upstream does: a plain split at the first
/// `#`. A `#` inside a string literal only ever hides a hit, never invents
/// one, so no tokenizer.
pub fn strip_code(raw: &str) -> &str {
    match raw.find('#') {
        Some(i) => &raw[..i],
        None => raw,
    }
}

/// True when a comment-stripped code fragment fakes macOS.
pub fn is_fake_code(code: &str) -> bool {
    FAKE_RES.iter().any(|re| re.is_match(code))
}

/// True when the whole file text carries a `platforms("macos")` spec.
pub fn is_marked_file(text: &str) -> bool {
    MARKER_RE.is_match(text)
}

/// `(lineno, trimmed raw line)` hits for one file's text, skipping the whole
/// file when it is marked and skipping lines carrying the opt-out.
pub fn file_fake_hits(text: &str) -> Vec<(usize, String)> {
    if is_marked_file(text) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, raw) in text.split('\n').enumerate() {
        if raw.contains(OPT_OUT) {
            continue;
        }
        if is_fake_code(strip_code(raw)) {
            out.push((i + 1, raw.trim().to_string()));
        }
    }
    out
}

fn read_test_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

fn absolutize(p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    }
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| absolutize(p))
}

fn rel_posix(path: &Path, base: &Path) -> Option<String> {
    let rel = path.strip_prefix(base).ok()?;
    let mut s = String::new();
    for (i, comp) in rel.components().enumerate() {
        if i > 0 {
            s.push('/');
        }
        s.push_str(&comp.as_os_str().to_string_lossy().replace('\\', "/"));
    }
    Some(s)
}

/// Map repo-relative posix test path -> `[(lineno, line)]` of un-opted-out
/// macOS fakes, in sorted path order. Mirrors
/// `find_unmarked_fakes(root, repo_root)`.
pub fn find_unmarked_fakes(root: &Path, repo_root: &Path) -> BTreeMap<String, Vec<(usize, String)>> {
    let mut hits: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    let root_canon = canonical(root);
    let repo_canon = canonical(repo_root);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            let path = entry.path();
            let ftype = match entry.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ftype.is_dir() {
                stack.push(path);
                continue;
            }
            if !ftype.is_file() && !ftype.is_symlink() {
                continue;
            }
            let name = match path.file_name().and_then(|n| n.to_str()) {
                Some(n) => n,
                None => continue,
            };
            if !(name.starts_with("test_") && name.ends_with(".py")) {
                continue;
            }
            let Some(text) = read_test_text(&path) else {
                continue;
            };
            let lines = file_fake_hits(&text);
            if lines.is_empty() {
                continue;
            }
            let resolved = canonical(&path);
            let base = if rel_posix(&resolved, &repo_canon).is_some() {
                &repo_canon
            } else {
                &root_canon
            };
            if let Some(rel) = rel_posix(&resolved, base) {
                hits.insert(rel, lines);
            }
        }
    }
    hits
}

/// Hits not covered by [`BASELINE`], in sorted path order.
pub fn new_hits<'a>(
    hits: &'a BTreeMap<String, Vec<(usize, String)>>,
) -> Vec<(&'a String, &'a Vec<(usize, String)>)> {
    hits
        .iter()
        .filter(|(rel, _)| !BASELINE.contains(&rel.as_str()))
        .collect()
}

/// Baseline entries with no current hit: stale, fail the check.
pub fn stale_entries(hits: &BTreeMap<String, Vec<(usize, String)>>) -> Vec<&'static str> {
    BASELINE
        .iter()
        .filter(|rel| !hits.contains_key(*rel))
        .copied()
        .collect()
}

/// `1` when `new` or `stale` is non-empty, else `0`. Mirrors `main`'s return
/// (`2` for a missing `tests_root` is [`MISSING_DIR_EXIT`]).
pub fn exit_code(new_count: usize, stale_count: usize) -> i32 {
    if new_count > 0 || stale_count > 0 {
        1
    } else {
        0
    }
}

/// Exit status `main` returns when the tests root is not a directory.
pub const MISSING_DIR_EXIT: i32 = 2;

/// One `file:line: ...` report line, mirroring `main`'s stdout format.
pub fn format_hit(rel: &str, lineno: usize, line: &str) -> String {
    format!(r#"{rel}:{lineno}: fakes macOS without @pytest.mark.{MARKER}: {line}"#)
}

/// One stale-baseline report line, mirroring `main`'s stdout format.
pub fn format_stale(rel: &str) -> String {
    format!("{rel}: listed in _BASELINE but no longer fakes macOS — remove the entry")
}
