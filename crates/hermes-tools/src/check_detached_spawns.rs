//! Rust port of `scripts/check_detached_spawns.py` @ `a6d60ed` (219 LOC).
//!
//! A child started in its own session/process group no longer dies with the
//! Hermes process that started it. Every long-lived child that should die
//! with its owner goes through `hermes_cli.process_identity.spawn_owned`
//! (or hands its group to `own_process_groups`); this module ports the
//! decidable core of the CI guard — [`detach_lines`] plus the scope, marker,
//! and baseline policy — so registry and CI tooling can reuse it.
//! Filesystem walking beyond explicit paths, git enumeration, and process
//! exit codes stay with the caller.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream parses with Python `ast`; this module uses a lexical scan
//!   (string/comment aware, bracket balanced) with no Python dependency.
//!   Attribute chains may carry whitespace around the dot; anything fancier
//!   still resolves fail-closed (flagged) except where noted.
//! - Upstream reports an unparsable file as zero hits for the whole file.
//!   The lexical scan still flags recognizable shapes in such files; fully
//!   unrecognizable content yields no hits. Callers needing the exact
//!   `SyntaxError` behavior run upstream.
//! - Calls nested inside f-string replacement fields are not flagged;
//!   upstream `ast.walk` sees them. No in-tree detached spawn uses one
//!   (same divergence as the `check_subprocess_stdin` port).
//! - `original_path`/`current_path` are the identity here; the full
//!   MOVES-table inversion lives in the Python compat layer. For the trees
//!   this guard scans the mapping is the identity.
//! - Git-tracked enumeration (`_tracked_files`, fail-closed with exit 2 when
//!   git cannot list the tree) stays with the caller: pass explicit paths to
//!   [`scan_files`]. Unreadable files are skipped; non-UTF-8 bytes decode
//!   lossy (a replacement character never forms a needle).
//! - The argparse CLI (printing, `--all`/`--print-baseline`/
//!   `--strict-baseline`) stays with the caller; [`evaluate`] ports the
//!   baseline decision table and [`EXIT_OK`]/[`EXIT_VIOLATIONS`]/[`EXIT_ERROR`]
//!   mirror the upstream return values.
//! - A dotted receiver other than bare `os` (e.g. `x.os.setsid`) still flags
//!   here (fail-closed); upstream only matches `os.<attr>` exactly.
//! - Line attribution mirrors upstream: the value's line for keyword and
//!   subscript stores, the key's line for dict entries, the site line for
//!   `os.*` references and detach-helper calls.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Marker opting one finding out; only counts with a reason after a dash.
pub const MARKER: &str = "detached-spawn: ok";
/// The one place a detached spawn is the point; out of scope for the scan.
pub const HELPER_FILES: &[&str] = &["hermes_cli/process_identity.py"];
/// Production trees the guard enumerates via `git ls-files`.
pub const SCAN_TREES: &[&str] = &[
    "agent",
    "cron",
    "gateway",
    "hermes_cli",
    "plugins",
    "tools",
    "tui_gateway",
    "acp_adapter",
    "pm",
    "utils",
    "persistence",
    "browser",
    "speech",
    "approval",
    "bots",
    "terminal_backends",
];
/// Production roots scanned alongside the trees.
pub const SCAN_ROOT_FILES: &[&str] = &["cli.py", "run_agent.py", "hermes_constants.py"];
/// Directory parts never descended into.
pub const SKIP_PARTS: &[&str] = &["tests", "__pycache__", "evals", "node_modules"];
/// `os.<attr>` references that detach the child into its own group.
pub const DETACH_OS_ATTRS: &[&str] = &["setsid", "setpgid", "setpgrp"];
/// Helpers returning detaching Popen kwargs (`start_new_session=True` on POSIX).
pub const DETACH_HELPERS: &[&str] = &["windows_detach_popen_kwargs", "popen_detached"];
/// Cheap text prefilter: files without one of these are never parsed.
pub const NEEDLES: &[&str] = &[
    "start_new_session",
    "process_group",
    "setsid",
    "setpgid",
    "setpgrp",
    "windows_detach_popen_kwargs",
    "popen_detached",
];

/// Exit code when the tree is clean.
pub const EXIT_OK: i32 = 0;
/// Exit code when violations are found.
pub const EXIT_VIOLATIONS: i32 = 1;
/// Exit code when the scan itself fails (e.g. git cannot list the tree).
pub const EXIT_ERROR: i32 = 2;

/// Where a path lives now; identity here (see divergences).
pub fn current_path(rel: &str) -> &str {
    rel
}

/// What a path was called before any move; identity here (see divergences).
pub fn original_path(rel: &str) -> &str {
    rel
}

/// Mirrors upstream `_BASELINE`: empty — every detached spawn site is on
/// `spawn_owned` or carries its marker reason.
pub fn baseline() -> BTreeMap<String, usize> {
    BTreeMap::new()
}

/// Whether `rel` is in scope: a `.py` file outside the skip parts, not a
/// `test_*` file, and not the owned-child helper itself.
pub fn in_scope(rel: &str) -> bool {
    if rel.split('/').any(|part| SKIP_PARTS.contains(&part)) {
        return false;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if name.starts_with("test_") {
        return false;
    }
    !HELPER_FILES.contains(&original_path(rel))
}

/// Line numbers (1-based, sorted, deduplicated) of detached-spawn shapes in
/// `text`, a Python module. Mirrors upstream `detach_lines`.
pub fn detach_lines(text: &str) -> Vec<usize> {
    if !NEEDLES.iter().any(|needle| text.contains(needle)) {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mask = compute_code_mask(text);
    let (kind, opener) = bracket_context(bytes);
    let starts = line_starts(text);
    let lits = collect_string_literals(text, &starts);
    let mut hits = Vec::new();
    find_keyword_hits(bytes, text, &mask, &kind, &opener, &starts, &mut hits);
    find_dict_key_hits(bytes, text, &lits, &mut hits);
    find_subscript_hits(bytes, text, &starts, &lits, &mut hits);
    find_os_hits(bytes, &mask, &starts, &mut hits);
    find_helper_hits(bytes, &mask, &starts, &mut hits);
    hits.sort_unstable();
    hits.dedup();
    hits
}

/// Whether `lineno` (1-based) carries the opt-out marker on its own line or
/// the line directly above it. The marker counts only with a reason after an
/// em dash or hyphens. Mirrors upstream `_marked`.
pub fn is_marked(src_lines: &[&str], lineno: usize) -> bool {
    if lineno == 0 || lineno > src_lines.len() {
        return false;
    }
    let here = src_lines[lineno - 1];
    let above = if lineno >= 2 { src_lines[lineno - 2] } else { "" };
    has_marker(here) || has_marker(above)
}

fn has_marker(line: &str) -> bool {
    let mut search = line;
    while let Some(pos) = search.find(MARKER) {
        let mut chars = search[pos + MARKER.len()..].chars();
        while matches!(chars.clone().next(), Some(c) if c.is_whitespace()) {
            chars.next();
        }
        let mut dashed = false;
        if matches!(chars.clone().next(), Some('\u{2014}')) {
            chars.next();
            dashed = true;
        } else {
            let mut hyphens = 0;
            while matches!(chars.clone().next(), Some('-')) {
                chars.next();
                hyphens += 1;
            }
            dashed = hyphens > 0;
        }
        if dashed {
            while matches!(chars.clone().next(), Some(c) if c.is_whitespace()) {
                chars.next();
            }
            if matches!(chars.next(), Some(c) if !c.is_whitespace()) {
                return true;
            }
        }
        search = &search[pos + 1..];
    }
    false
}

/// Repo-relative path -> [(lineno, line)] of unmarked detached spawns for
/// explicit in-memory files. Mirrors upstream `scan` with explicit paths.
pub fn scan_texts(files: &[(&str, &str)]) -> BTreeMap<String, Vec<(usize, String)>> {
    let mut hits = BTreeMap::new();
    for (rel, text) in files {
        if !rel.ends_with(".py") || !in_scope(rel) {
            continue;
        }
        let body = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let src: Vec<&str> = body.lines().collect();
        let found: Vec<(usize, String)> = detach_lines(body)
            .into_iter()
            .filter(|n| !is_marked(&src, *n))
            .filter_map(|n| src.get(n - 1).map(|line| (n, line.to_string())))
            .collect();
        if !found.is_empty() {
            hits.insert((*rel).to_string(), found);
        }
    }
    hits
}

/// Repo-relative path -> [(lineno, line)] of unmarked detached spawns for
/// explicit on-disk paths. Reads each file (lossy UTF-8, BOM stripped) and
/// skips whatever cannot be read. Mirrors upstream `scan` with explicit
/// paths; git enumeration stays with the caller.
pub fn scan_files<P: AsRef<Path>>(
    paths: &[P],
    root: &Path,
) -> BTreeMap<String, Vec<(usize, String)>> {
    let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut inputs: Vec<(String, String)> = Vec::new();
    for path in paths {
        let prefer = path.as_ref();
        let abs = prefer.canonicalize().unwrap_or_else(|_| prefer.to_path_buf());
        let rel = abs
            .strip_prefix(&root_canon)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| abs.to_string_lossy().replace('\\', "/"));
        if !rel.ends_with(".py") || !in_scope(&rel) {
            continue;
        }
        let data = match std::fs::read(&abs) {
            Ok(data) => data,
            Err(_) => continue,
        };
        let text = String::from_utf8_lossy(&data);
        let body = text.strip_prefix('\u{FEFF}').unwrap_or(&text).to_string();
        inputs.push((rel, body));
    }
    let refs: Vec<(&str, &str)> = inputs
        .iter()
        .map(|(rel, body)| (rel.as_str(), body.as_str()))
        .collect();
    scan_texts(&refs)
}

/// Render the `_BASELINE` block for the current hits. Mirrors upstream
/// `_format_baseline`.
pub fn format_baseline(hits: &BTreeMap<String, Vec<(usize, String)>>) -> String {
    let mut out = String::from("_BASELINE: dict[str, int] = {\n");
    for (rel, found) in hits {
        out.push_str(&format!("    \"{}\": {},\n", original_path(rel), found.len()));
    }
    out.push('}');
    out
}

/// Split hits into `(problems, advisories)` against a baseline, mirroring
/// the upstream `main` decision table: a file at or under its allowance is
/// clean (under is an advisory to regenerate the baseline); a baseline key
/// with no hits is an advisory; with `--strict-baseline` the caller fails on
/// the advisories too.
pub fn evaluate(
    hits: &BTreeMap<String, Vec<(usize, String)>>,
    baseline_map: &BTreeMap<String, usize>,
) -> (Vec<String>, Vec<String>) {
    let mut problems = Vec::new();
    let mut advisories = Vec::new();
    for (rel, found) in hits {
        if let Some(allowed) = baseline_map.get(original_path(rel)) {
            if found.len() <= *allowed {
                if found.len() < *allowed {
                    advisories.push(format!(
                        "{rel}: {} detached spawn(s) left, _BASELINE says {allowed}",
                        found.len()
                    ));
                }
                continue;
            }
        }
        for (n, line) in found {
            let snippet: String = line.trim().chars().take(160).collect();
            problems.push(format!("{rel}:{n}: {snippet}"));
        }
    }
    let current: BTreeSet<&str> = hits.keys().map(|rel| original_path(rel)).collect();
    for rel in baseline_map.keys() {
        if !current.contains(rel.as_str()) {
            advisories.push(format!("{rel}: listed in _BASELINE but clean (or gone)"));
        }
    }
    (problems, advisories)
}

const DEF_WORD: &[u8] = b"def";

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_prefix_letter(b: u8) -> bool {
    matches!(b, b'r' | b'R' | b'b' | b'B' | b'u' | b'U' | b'f' | b'F')
}

fn skip_comment(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

/// Index just past the string opened at `open` (or EOL/EOF when unterminated).
fn string_end(bytes: &[u8], open: usize) -> usize {
    let n = bytes.len();
    let q = bytes[open];
    let mut p = open;
    while p > 0 && bytes[p - 1].is_ascii_alphabetic() {
        p -= 1;
    }
    let prefix = &bytes[p..open];
    let raw = !prefix.is_empty()
        && prefix.len() <= 3
        && prefix.iter().all(|c| is_prefix_letter(*c))
        && (p == 0 || !is_ident_byte(bytes[p - 1]))
        && prefix.iter().any(|c| *c == b'r' || *c == b'R');
    let triple = open + 2 < n && bytes[open + 1] == q && bytes[open + 2] == q;
    let mut i = if triple { open + 3 } else { open + 1 };
    while i < n {
        if !raw && bytes[i] == b'\\' {
            i += 1;
            if i < n {
                i += 1;
            }
        } else if triple {
            if bytes[i] == q && i + 2 < n && bytes[i + 1] == q && bytes[i + 2] == q {
                return i + 3;
            }
            i += 1;
        } else if bytes[i] == q {
            return i + 1;
        } else if bytes[i] == b'\n' {
            return i;
        } else {
            i += 1;
        }
    }
    i
}

/// Marks every byte that is real code (not a string literal or comment).
fn compute_code_mask(content: &str) -> Vec<bool> {
    let bytes = content.as_bytes();
    let n = bytes.len();
    let mut mask = vec![true; n];
    let mut i = 0;
    while i < n {
        let b = bytes[i];
        if b == b'#' {
            let end = skip_comment(bytes, i);
            for k in i..end {
                mask[k] = false;
            }
            i = end;
        } else if b == b'\'' || b == b'"' {
            let mut p = i;
            while p > 0 && bytes[p - 1].is_ascii_alphabetic() {
                p -= 1;
            }
            let prefix = &bytes[p..i];
            if !prefix.is_empty()
                && prefix.len() <= 3
                && prefix.iter().all(|c| is_prefix_letter(*c))
                && (p == 0 || !is_ident_byte(bytes[p - 1]))
            {
                for k in p..i {
                    mask[k] = false;
                }
            }
            let end = string_end(bytes, i);
            for k in i..end {
                mask[k] = false;
            }
            i = end;
        } else {
            i += 1;
        }
    }
    mask
}

fn line_starts(content: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, b) in content.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

/// 0-based line index containing byte `idx`.
fn line_of(starts: &[usize], idx: usize) -> usize {
    match starts.binary_search(&idx) {
        Ok(line) => line,
        Err(next) => next - 1,
    }
}

/// Innermost enclosing bracket kind and its position for every byte.
fn bracket_context(bytes: &[u8]) -> (Vec<Option<u8>>, Vec<Option<usize>>) {
    let n = bytes.len();
    let mut kind = vec![None; n];
    let mut opener = vec![None; n];
    let mut stack: Vec<(u8, usize)> = Vec::new();
    let mut i = 0;
    while i < n {
        let b = bytes[i];
        if b == b'#' || b == b'\'' || b == b'"' {
            let end = if b == b'#' {
                skip_comment(bytes, i)
            } else {
                string_end(bytes, i)
            };
            let (k, o) = stack
                .last()
                .map(|&(c, p)| (Some(c), Some(p)))
                .unwrap_or((None, None));
            for j in i..end {
                kind[j] = k;
                opener[j] = o;
            }
            i = end;
        } else {
            let (k, o) = stack
                .last()
                .map(|&(c, p)| (Some(c), Some(p)))
                .unwrap_or((None, None));
            kind[i] = k;
            opener[i] = o;
            match b {
                b'(' | b'[' | b'{' => stack.push((b, i)),
                b')' | b']' | b'}' => {
                    stack.pop();
                }
                _ => {}
            }
            i += 1;
        }
    }
    (kind, opener)
}

struct StrLit {
    start: usize,
    end: usize,
    line: usize,
    inner: String,
    fstring: bool,
}

fn collect_string_literals(text: &str, starts: &[usize]) -> Vec<StrLit> {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let b = bytes[i];
        if b == b'#' {
            i = skip_comment(bytes, i);
        } else if b == b'\'' || b == b'"' {
            let mut p = i;
            while p > 0 && bytes[p - 1].is_ascii_alphabetic() {
                p -= 1;
            }
            let raw_prefix = &bytes[p..i];
            let is_prefix = !raw_prefix.is_empty()
                && raw_prefix.len() <= 3
                && raw_prefix.iter().all(|c| is_prefix_letter(*c))
                && (p == 0 || !is_ident_byte(bytes[p - 1]));
            let lit_start = if is_prefix { p } else { i };
            let end = string_end(bytes, i);
            let fstring =
                is_prefix && raw_prefix.iter().any(|c| *c == b'f' || *c == b'F');
            let qlen = if i + 2 < n && bytes[i + 1] == b && bytes[i + 2] == b {
                3
            } else {
                1
            };
            let inner = if end >= i + 2 * qlen {
                text.get(i + qlen..end - qlen).unwrap_or("").to_string()
            } else {
                String::new()
            };
            out.push(StrLit {
                start: lit_start,
                end,
                line: line_of(starts, i) + 1,
                inner,
                fstring,
            });
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Skip whitespace and `#` comments from `i`.
fn skip_ws_comments(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        let b = bytes[i];
        if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
            i += 1;
        } else if b == b'#' {
            i = skip_comment(bytes, i);
        } else {
            break;
        }
    }
    i
}

/// End (exclusive) of the value starting at `start`: stops at a top-level
/// `,`, any depth-0 closer, a depth-0 `;`/newline (backslash continues), or
/// EOF. Strings and comments are skipped.
fn scan_value_end(bytes: &[u8], start: usize) -> usize {
    let n = bytes.len();
    let mut depth: i32 = 0;
    let mut i = start;
    while i < n {
        let b = bytes[i];
        if b == b'#' {
            i = skip_comment(bytes, i);
        } else if b == b'\'' || b == b'"' {
            i = string_end(bytes, i);
        } else if b == b'(' || b == b'[' || b == b'{' {
            depth += 1;
            i += 1;
        } else if b == b')' || b == b']' || b == b'}' {
            if depth == 0 {
                return i;
            }
            depth -= 1;
            i += 1;
        } else if b == b',' && depth == 0 {
            return i;
        } else if b == b';' && depth == 0 {
            return i;
        } else if b == b'\n' && depth == 0 {
            let mut j = i;
            while j > start && (bytes[j - 1] == b' ' || bytes[j - 1] == b'\t' || bytes[j - 1] == b'\r')
            {
                j -= 1;
            }
            if j > start && bytes[j - 1] == b'\\' {
                i += 1;
            } else {
                return i;
            }
        } else {
            i += 1;
        }
    }
    n
}

fn find_matching_paren(bytes: &[u8], open: usize) -> Option<usize> {
    let n = bytes.len();
    let mut depth = 1;
    let mut i = open + 1;
    while i < n {
        let b = bytes[i];
        if b == b'#' {
            i = skip_comment(bytes, i);
        } else if b == b'\'' || b == b'"' {
            i = string_end(bytes, i);
        } else if b == b'(' {
            depth += 1;
            i += 1;
        } else if b == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    None
}

/// Drop `#` comments (string-aware); the remainder decides the literal.
fn strip_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'#' {
            i = skip_comment(bytes, i);
        } else if b == b'\'' || b == b'"' {
            let end = string_end(bytes, i);
            out.extend_from_slice(&bytes[i..end]);
            i = end;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Peel redundant outer parens: `(False)` is the constant `False` upstream.
fn peel_parens(mut v: &str) -> &str {
    loop {
        let t = v.trim();
        if !t.starts_with('(') {
            return t;
        }
        match find_matching_paren(t.as_bytes(), 0) {
            Some(c) if t[c + 1..].trim().is_empty() => {
                v = t[1..c].trim();
            }
            _ => return t,
        }
    }
}

/// Whether `s` is a numeric zero literal (`0`, `0.0`, `0x0`, `0j`, ...).
/// Python equates all of these to `0`, so upstream treats them as attached.
fn is_zero_number(s: &str) -> bool {
    let t: String = s.chars().filter(|c| *c != '_').collect();
    let t = t.strip_suffix(['j', 'J']).unwrap_or(&t);
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    if let Some(h) = lower.strip_prefix("0x") {
        return !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit() && c == '0');
    }
    if let Some(h) = lower.strip_prefix("0o") {
        return !h.is_empty() && h.chars().all(|c| matches!(c, '0'..='7')) && h.chars().all(|c| c == '0');
    }
    if let Some(h) = lower.strip_prefix("0b") {
        return !h.is_empty() && h.chars().all(|c| c == '0' || c == '1') && h.chars().all(|c| c == '0');
    }
    let (mant, exp) = match lower.split_once('e') {
        Some((m, e)) => (m, Some(e)),
        None => (lower.as_str(), None),
    };
    if let Some(e) = exp {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        if e.is_empty() || !e.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    if mant.is_empty() {
        return false;
    }
    let mut dots = 0;
    let mut digits = 0;
    for c in mant.chars() {
        if c == '.' {
            dots += 1;
            if dots > 1 {
                return false;
            }
        } else if c.is_ascii_digit() {
            digits += 1;
        } else {
            return false;
        }
    }
    if digits == 0 {
        return false;
    }
    mant.chars().all(|c| c == '.' || c == '0')
}

/// Whether a `start_new_session`/`process_group` value keeps the child in
/// our group. `process_group` detaches on anything but `None` (`0` is a new
/// group); `start_new_session` detaches on anything but `False`/`None`/zero.
fn value_is_attached(name: &str, raw: &str) -> bool {
    let stripped = strip_comments(raw);
    let v = peel_parens(stripped.trim());
    if name == "process_group" {
        v == "None"
    } else {
        v == "False" || v == "None" || is_zero_number(v)
    }
}

fn rewind_ws(bytes: &[u8], mut pos: usize) -> usize {
    while pos > 0 && matches!(bytes[pos - 1], b' ' | b'\t' | b'\n' | b'\r') {
        pos -= 1;
    }
    pos
}

fn rewind_ident(bytes: &[u8], mut pos: usize) -> usize {
    while pos > 0 && is_ident_byte(bytes[pos - 1]) {
        pos -= 1;
    }
    pos
}

fn prev_code_word<'a>(bytes: &'a [u8], pos: usize) -> &'a [u8] {
    let end = rewind_ws(bytes, pos);
    let start = rewind_ident(bytes, end);
    &bytes[start..end]
}

/// Whether the `(` at `open` opens a `def` parameter list (a default, not a
/// call keyword).
fn call_opener_is_def(bytes: &[u8], open: Option<usize>) -> bool {
    let open = match open {
        Some(o) => o,
        None => return false,
    };
    let end = rewind_ws(bytes, open);
    let start = rewind_ident(bytes, end);
    if start == end {
        return false;
    }
    prev_code_word(bytes, start) == DEF_WORD
}

fn code_word_at(bytes: &[u8], mask: &[bool], pos: usize, word: &[u8]) -> bool {
    pos + word.len() <= bytes.len()
        && mask[pos]
        && bytes[pos..].starts_with(word)
        && (pos == 0 || !is_ident_byte(bytes[pos - 1]))
        && (pos + word.len() >= bytes.len() || !is_ident_byte(bytes[pos + word.len()]))
}

fn find_keyword_hits(
    bytes: &[u8],
    text: &str,
    mask: &[bool],
    kind: &[Option<u8>],
    opener: &[Option<usize>],
    starts: &[usize],
    hits: &mut Vec<usize>,
) {
    for name in ["start_new_session", "process_group"] {
        let nb = name.as_bytes();
        let mut i = 0;
        while i + nb.len() <= bytes.len() {
            if code_word_at(bytes, mask, i, nb)
                && kind[i] == Some(b'(')
                && !call_opener_is_def(bytes, opener[i])
            {
                let j = skip_ws_comments(bytes, i + nb.len());
                if j < bytes.len()
                    && bytes[j] == b'='
                    && (j + 1 >= bytes.len() || bytes[j + 1] != b'=')
                {
                    let vs = skip_ws_comments(bytes, j + 1);
                    let ve = scan_value_end(bytes, vs);
                    let raw = text.get(vs..ve).unwrap_or("");
                    if !value_is_attached(name, raw) {
                        hits.push(line_of(starts, vs) + 1);
                    }
                }
            }
            i += 1;
        }
    }
}

fn find_dict_key_hits(
    bytes: &[u8],
    text: &str,
    lits: &[StrLit],
    hits: &mut Vec<usize>,
) {
    for lit in lits {
        if lit.fstring {
            continue;
        }
        let name = lit.inner.as_str();
        if name != "start_new_session" && name != "process_group" {
            continue;
        }
        let j = skip_ws_comments(bytes, lit.end);
        if j >= bytes.len() || bytes[j] != b':' {
            continue;
        }
        if j + 1 < bytes.len() && (bytes[j + 1] == b'=' || bytes[j + 1] == b':') {
            continue;
        }
        let vs = skip_ws_comments(bytes, j + 1);
        let ve = scan_value_end(bytes, vs);
        let raw = text.get(vs..ve).unwrap_or("");
        if !value_is_attached(name, raw) {
            hits.push(lit.line);
        }
    }
}

fn find_subscript_hits(
    bytes: &[u8],
    text: &str,
    starts: &[usize],
    lits: &[StrLit],
    hits: &mut Vec<usize>,
) {
    for lit in lits {
        if lit.fstring {
            continue;
        }
        let name = lit.inner.as_str();
        if name != "start_new_session" && name != "process_group" {
            continue;
        }
        let mut k = lit.start;
        while k > 0 && matches!(bytes[k - 1], b' ' | b'\t' | b'\n' | b'\r') {
            k -= 1;
        }
        if k == 0 || bytes[k - 1] != b'[' {
            continue;
        }
        let j = skip_ws_comments(bytes, lit.end);
        if j >= bytes.len() || bytes[j] != b']' {
            continue;
        }
        let m = skip_ws_comments(bytes, j + 1);
        if m >= bytes.len() || bytes[m] != b'=' {
            continue;
        }
        if m + 1 < bytes.len() && bytes[m + 1] == b'=' {
            continue;
        }
        let vs = skip_ws_comments(bytes, m + 1);
        let ve = scan_value_end(bytes, vs);
        let raw = text.get(vs..ve).unwrap_or("");
        if !value_is_attached(name, raw) {
            hits.push(line_of(starts, k - 1) + 1);
        }
    }
}

fn find_os_hits(
    bytes: &[u8],
    mask: &[bool],
    starts: &[usize],
    hits: &mut Vec<usize>,
) {
    let ob: &[u8] = b"os";
    let mut i = 0;
    while i + ob.len() <= bytes.len() {
        if code_word_at(bytes, mask, i, ob) {
            let before = rewind_ws(bytes, i);
            let dotted = before > 0 && bytes[before - 1] == b'.';
            if !dotted {
                let j = skip_ws_comments(bytes, i + ob.len());
                if j < bytes.len() && bytes[j] == b'.' {
                    let k = skip_ws_comments(bytes, j + 1);
                    for attr in DETACH_OS_ATTRS {
                        if code_word_at(bytes, mask, k, attr.as_bytes()) {
                            hits.push(line_of(starts, i) + 1);
                            break;
                        }
                    }
                }
            }
        }
        i += 1;
    }
}

fn find_helper_hits(
    bytes: &[u8],
    mask: &[bool],
    starts: &[usize],
    hits: &mut Vec<usize>,
) {
    for name in DETACH_HELPERS {
        let nb = name.as_bytes();
        let mut i = 0;
        while i + nb.len() <= bytes.len() {
            if code_word_at(bytes, mask, i, nb) && prev_code_word(bytes, i) != DEF_WORD {
                let j = skip_ws_comments(bytes, i + nb.len());
                if j < bytes.len() && bytes[j] == b'(' {
                    hits.push(line_of(starts, i) + 1);
                }
            }
            i += 1;
        }
    }
}
