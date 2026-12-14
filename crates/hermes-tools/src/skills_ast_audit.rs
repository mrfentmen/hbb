//! AST-level deep audit for skill Python files.
//!
//! Ported from `tools/skills_ast_audit.py` @ a6d60ed (92 LOC). Opt-in
//! diagnostic behind `hermes skills audit --deep`, not a security gate
//! (SECURITY.md §2.4): dynamic import / attribute access is flagged for
//! human review because every pattern has legitimate uses, so findings are
//! hints, not verdicts.
//!
//! # Contract
//!
//! - [`ast_scan_path`] scans one `.py` file or every `.py` file under a
//!   directory; anything else (missing paths, non-Python files) yields `[]`.
//! - Directory scans skip subtrees rooted at an ignored directory
//!   (`__pycache__`, `.venv`, `venv`, `node_modules`).
//! - [`format_ast_report`] renders the plain-text (Rich-markup-free) report
//!   grouped by file.
//!
//! # Documented divergences
//!
//! - Upstream walks a real Python AST (`ast.parse` + `NodeVisitor`). This
//!   port is a line-oriented text scan with string/comment awareness: a
//!   call split across several lines is not joined, so a multi-line call
//!   is missed while a single-line call is always caught. The tool only
//!   emits review hints, and the missed shape is still surfaced by the
//!   neighbouring single-line findings in practice.
//! - Upstream returns `[]` for the whole file when `ast.parse` raises
//!   (`SyntaxError`, `ValueError`, `RecursionError`). The text scan is
//!   total — it cannot throw — so findings from the readable lines are
//!   kept; a file with no single-line patterns still yields `[]`.
//! - Directory order is by relative POSIX path; the grouped report sorts
//!   findings by `(file, line, pattern, description)` exactly like upstream.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// One audit hit: `(file, line, pattern_id, description)`, like the
/// upstream `Finding` tuple.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AstFinding {
    /// File display name: bare file name for a file scan, POSIX-style
    /// relative path for a directory scan.
    pub file: String,
    /// 1-based line number.
    pub line: usize,
    /// One of `dynamic_import`, `dynamic_import_computed`,
    /// `dynamic_getattr`, `dict_access`, `importlib_import`.
    pub pattern_id: &'static str,
    /// Human-review hint, never a verdict.
    pub description: String,
}

fn finding(file: &str, line: usize, pattern_id: &'static str, desc: String) -> AstFinding {
    AstFinding {
        file: file.to_string(),
        line,
        pattern_id,
        description: desc,
    }
}

fn is_importlib(name: &str) -> bool {
    name == "importlib" || name.starts_with("importlib.")
}

fn is_triple(line: &[char], i: usize, q: char) -> bool {
    line.get(i + 1) == Some(&q) && line.get(i + 2) == Some(&q)
}

/// Index just past the closing triple quote at or after `from`, or `None`.
fn close_triple(line: &[char], from: usize, q: char) -> Option<usize> {
    let mut i = from;
    while i < line.len() {
        if line[i] == q && line.get(i + 1) == Some(&q) && line.get(i + 2) == Some(&q) {
            return Some(i + 3);
        }
        i += 1;
    }
    None
}

/// Index just past the closing single quote opened at `start`, or the line
/// end when unterminated.
fn skip_quoted(line: &[char], start: usize, q: char) -> usize {
    let mut i = start + 1;
    while i < line.len() {
        if line[i] == '\\' {
            i += 2;
            continue;
        }
        if line[i] == q {
            return i + 1;
        }
        i += 1;
    }
    line.len()
}

/// Replace string-literal contents and comments with spaces, keeping the
/// length so masked indices still address the original line. An open
/// `'''`/`"""` carries across lines via `in_triple`.
fn mask_line(line: &[char], in_triple: &mut Option<char>) -> Vec<char> {
    let mut out = vec![' '; line.len()];
    let mut i = 0;
    if let Some(q) = *in_triple {
        match close_triple(line, 0, q) {
            Some(end) => {
                i = end;
                *in_triple = None;
            }
            None => return out,
        }
    }
    while i < line.len() {
        let c = line[i];
        if c == '#' {
            break;
        }
        if c == '\'' || c == '"' {
            if is_triple(line, i, c) {
                match close_triple(line, i + 3, c) {
                    Some(end) => i = end,
                    None => {
                        *in_triple = Some(c);
                        break;
                    }
                }
            } else {
                i = skip_quoted(line, i, c);
            }
            continue;
        }
        out[i] = c;
        i += 1;
    }
    out
}

/// Ranges of `;`-separated statements in one (already masked) line.
fn statements(masked: &[char]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut start = 0;
    for (i, &c) in masked.iter().enumerate() {
        if c == ';' {
            ranges.push((start, i));
            start = i + 1;
        }
    }
    ranges.push((start, masked.len()));
    ranges
}

/// `s` starts with keyword `kw` followed by a blank (so `importlib = 1`
/// does not match `import`).
fn strip_keyword<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(kw)?;
    match rest.chars().next() {
        Some(c) if c == ' ' || c == '\t' || c == '\x0C' => Some(rest),
        _ => None,
    }
}

/// Previous non-blank char before index `i`, if any.
fn prev_non_blank(line: &[char], i: usize) -> Option<char> {
    let mut k = i;
    while k > 0 {
        k -= 1;
        let c = line[k];
        if c != ' ' && c != '\t' && c != '\x0C' {
            return Some(c);
        }
    }
    None
}

/// Indices of the opening bracket of each `name(` / `name[` call site in
/// `masked`. With `attr`, the previous non-blank char must be `.` or `)`
/// (attribute call like `.import_module(` or `).__dict__[`); otherwise it
/// must not be part of a longer name or attribute (so `x.getattr(` and
/// `mygetattr(` are skipped for `getattr`).
fn call_sites(masked: &[char], name: &str, attr: bool, open: char) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + n.len() <= masked.len() {
        if masked[i..i + n.len()] == n[..] {
            let mut j = i + n.len();
            while j < masked.len() && (masked[j] == ' ' || masked[j] == '\t' || masked[j] == '\x0C')
            {
                j += 1;
            }
            if masked.get(j) == Some(&open) {
                let prev = prev_non_blank(masked, i);
                let ok = if attr {
                    matches!(prev, Some('.') | Some(')'))
                } else {
                    !matches!(prev, Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '.')
                };
                if ok {
                    out.push(j);
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Split the bracketed range opened at `open` (exclusive) into top-level
/// comma-separated arguments. `None` when unbalanced on this line.
fn bracket_args(orig: &[char], open: usize, close: char) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut depth: usize = 0;
    let mut i = open + 1;
    while i < orig.len() {
        let c = orig[i];
        if c == '\'' || c == '"' {
            let end = if is_triple(orig, i, c) {
                close_triple(orig, i + 3, c).unwrap_or(orig.len())
            } else {
                skip_quoted(orig, i, c)
            };
            cur.extend(orig[i..end].iter());
            i = end;
            continue;
        }
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                if depth == 0 {
                    if c == close {
                        args.push(cur);
                        return Some(args);
                    }
                    return None;
                }
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => args.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
        i += 1;
    }
    None
}

/// Drop a lone empty argument list (`f()` → no args).
fn nonempty(mut args: Vec<String>) -> Vec<String> {
    if args.len() == 1 && args[0].trim().is_empty() {
        args.clear();
    }
    args
}

/// `name=value` keyword shape (single `=`, not `==`): upstream sees no
/// positional argument there, so it is skipped, not flagged.
fn is_keyword_arg(arg: &str) -> bool {
    let trimmed = arg.trim();
    let b = trimmed.as_bytes();
    let mut i = 0;
    if i >= b.len() || !(b[i].is_ascii_alphabetic() || b[i] == b'_') {
        return false;
    }
    i += 1;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        i += 1;
    }
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\x0C') {
        i += 1;
    }
    if i >= b.len() || b[i] != b'=' {
        return false;
    }
    b.get(i + 1) != Some(&b'=')
}

/// Strip one numeric literal prefix, returning the rest. A leading `-` is
/// not part of the literal (upstream: `-1` is a `UnaryOp`, not a
/// `Constant`, so it still flags).
fn strip_number(t: &str) -> Option<&str> {
    let b = t.as_bytes();
    if b.is_empty() {
        return None;
    }
    if b[0].is_ascii_digit() {
        if b[0] == b'0' && b.len() > 2 && matches!(b[1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B')
        {
            let mut i = 2;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            return Some(&t[i..]);
        }
        let mut i = 0;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
            i += 1;
        }
        // Exponent sign glued to e/E (`1e-5`); a bare `+`/`-` (`1+2`) is
        // an operator, not part of the literal.
        if i >= 2
            && (b[i - 1] == b'e' || b[i - 1] == b'E')
            && i < b.len()
            && (b[i] == b'+' || b[i] == b'-')
        {
            let mut k = i + 1;
            let mut digits = 0;
            while k < b.len() && (b[k].is_ascii_digit() || b[k] == b'_') {
                k += 1;
                digits += 1;
            }
            if digits > 0 {
                i = k;
            }
        }
        return Some(&t[i..]);
    }
    if b[0] == b'.' && b.len() > 1 && b[1].is_ascii_digit() {
        let mut i = 1;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
            i += 1;
        }
        return Some(&t[i..]);
    }
    None
}

/// Strip one string literal prefix (`r""`, `b''`, plain, triple-quoted),
/// returning the rest. Byte-wise scan is safe: UTF-8 continuation bytes
/// never collide with ASCII quote/backslash bytes.
fn strip_string(t: &str) -> Option<&str> {
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b'r' | b'R' | b'u' | b'U' | b'b' | b'B' | b'f' | b'F')
    {
        i += 1;
    }
    let q = *b.get(i)?;
    if q != b'\'' && q != b'"' {
        return None;
    }
    let triple = b.get(i + 1) == Some(&q) && b.get(i + 2) == Some(&q);
    if triple {
        let mut j = i + 3;
        while j < b.len() {
            if b[j] == b'\\' {
                j += 2;
                continue;
            }
            if b[j] == q && b.get(j + 1) == Some(&q) && b.get(j + 2) == Some(&q) {
                return Some(&t[j + 3..]);
            }
            j += 1;
        }
        return None;
    }
    let mut j = i + 1;
    while j < b.len() {
        if b[j] == b'\\' {
            j += 2;
            continue;
        }
        if b[j] == q {
            return Some(&t[j + 1..]);
        }
        j += 1;
    }
    None
}

/// Upstream `isinstance(arg, ast.Constant)`: strings, numbers, `True` /
/// `False` / `None`, `...`. Anything composite (`''.join(..)`, `a + b`,
/// a bare name) is computed. The whole argument must be one literal —
/// `'a'.join(..)` starts with a literal but is not one.
fn is_literal_expr(arg: &str) -> bool {
    let t = arg.trim();
    if t.is_empty() {
        return false;
    }
    if t == "True" || t == "False" || t == "None" || t == "..." {
        return true;
    }
    if let Some(rest) = strip_number(t) {
        return rest.trim().is_empty();
    }
    if let Some(rest) = strip_string(t) {
        return rest.trim().is_empty();
    }
    false
}

/// Scan one source text. Never fails: hostile input yields the findings
/// collected so far (possibly none), like the upstream `suppress(...)`
/// around the visitor.
pub fn scan_source(content: &str, rel_path: &str) -> Vec<AstFinding> {
    let mut out = Vec::new();
    let mut in_triple: Option<char> = None;
    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let orig: Vec<char> = line.chars().collect();
        let masked = mask_line(&orig, &mut in_triple);
        for (start, end) in statements(&masked) {
            let m: String = masked[start..end].iter().collect();
            let o: String = orig[start..end].iter().collect();
            let s = m.trim_start();
            if let Some(rest) = strip_keyword(s, "import") {
                for part in rest.split(',') {
                    let name = part.split_whitespace().next().unwrap_or("");
                    if !name.is_empty() && is_importlib(name) {
                        out.push(finding(
                            rel_path,
                            line_no,
                            "importlib_import",
                            format!("import {name} — enables dynamic module loading"),
                        ));
                    }
                }
            } else if let Some(rest) = strip_keyword(s, "from") {
                let module = rest.split_whitespace().next().unwrap_or("");
                if !module.is_empty() && is_importlib(module) {
                    out.push(finding(
                        rel_path,
                        line_no,
                        "importlib_import",
                        format!("from {module} import ... — enables dynamic module loading"),
                    ));
                }
            }
            let mc: Vec<char> = m.chars().collect();
            let oc: Vec<char> = o.chars().collect();
            for site in call_sites(&mc, "import_module", true, '(') {
                out.push(finding(
                    rel_path,
                    line_no,
                    "dynamic_import",
                    "importlib.import_module() — loads arbitrary modules at runtime".to_string(),
                ));
            }
            for site in call_sites(&mc, "__import__", false, '(') {
                if let Some(args) = bracket_args(&oc, site, ')').map(nonempty) {
                    if let Some(first) = args.first() {
                        if !is_keyword_arg(first) && !is_literal_expr(first) {
                            out.push(finding(
                                rel_path,
                                line_no,
                                "dynamic_import_computed",
                                "__import__ with non-literal module name".to_string(),
                            ));
                        }
                    }
                }
            }
            for site in call_sites(&mc, "getattr", false, '(') {
                if let Some(args) = bracket_args(&oc, site, ')').map(nonempty) {
                    if args.len() > 1
                        && !is_keyword_arg(&args[1])
                        && !is_literal_expr(&args[1])
                    {
                        out.push(finding(
                            rel_path,
                            line_no,
                            "dynamic_getattr",
                            "getattr with non-literal attribute name".to_string(),
                        ));
                    }
                }
            }
            for site in call_sites(&mc, "__dict__", true, '[') {
                if let Some(args) = bracket_args(&oc, site, ']').map(nonempty) {
                    if !args.is_empty() && (args.len() != 1 || !is_literal_expr(&args[0])) {
                        out.push(finding(
                            rel_path,
                            line_no,
                            "dict_access",
                            "__dict__[<computed>] — dynamic attribute access".to_string(),
                        ));
                    }
                }
            }
        }
    }
    out
}

fn scan_file(path: &Path, rel: &str) -> Vec<AstFinding> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    scan_source(text, rel)
}

fn is_ignored(p: &Path) -> bool {
    p.components().any(|c| match c {
        Component::Normal(s) => {
            s == "__pycache__" || s == ".venv" || s == "venv" || s == "node_modules"
        }
        _ => false,
    })
}

fn collect_py(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut subdirs = Vec::new();
    for entry in entries.filter_map(|e| e.ok()) {
        let p = entry.path();
        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if is_ignored(&p) {
            continue;
        }
        if ft.is_symlink() {
            // Like `rglob`: symlinked dirs are not descended, symlinked
            // files still match `*.py`.
            if p.extension().and_then(|s| s.to_str()) == Some("py") && p.is_file() {
                out.push(p);
            }
            continue;
        }
        if ft.is_dir() {
            subdirs.push(p);
        } else if p.extension().and_then(|s| s.to_str()) == Some("py") {
            out.push(p);
        }
    }
    for d in subdirs {
        collect_py(&d, out);
    }
}

/// Scan one `.py` file or every `.py` file under a directory; `[]` for
/// non-Python/missing paths. File scans report the bare file name;
/// directory scans report the POSIX-style path relative to `path`.
pub fn ast_scan_path(path: &Path) -> Vec<AstFinding> {
    if path.is_file() {
        let is_py = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("py"));
        if !is_py {
            return Vec::new();
        }
        let rel = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        return scan_file(path, &rel);
    }
    if path.is_dir() {
        let mut files = Vec::new();
        collect_py(path, &mut files);
        let mut rels: Vec<(String, PathBuf)> = files
            .into_iter()
            .map(|f| {
                let rel = f
                    .strip_prefix(path)
                    .map(|r| {
                        r.components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_else(|_| f.to_string_lossy().into_owned());
                (rel, f)
            })
            .collect();
        rels.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = Vec::new();
        for (rel, f) in &rels {
            out.extend(scan_file(f, rel));
        }
        return out;
    }
    Vec::new()
}

/// Plain-text (Rich-markup-free) report grouped by file.
pub fn format_ast_report(findings: &[AstFinding], skill_name: &str) -> String {
    let header = if skill_name.is_empty() {
        "AST deep scan".to_string()
    } else {
        format!("AST deep scan: {skill_name}")
    };
    if findings.is_empty() {
        return format!("{header}\n  No dynamic import/access patterns detected.");
    }
    let mut sorted: Vec<&AstFinding> = findings.iter().collect();
    sorted.sort_by(|a, b| {
        (
            a.file.as_str(),
            a.line,
            a.pattern_id,
            a.description.as_str(),
        )
            .cmp(&(
                b.file.as_str(),
                b.line,
                b.pattern_id,
                b.description.as_str(),
            ))
    });
    let mut lines = vec![header, format!("  {} finding(s):", findings.len())];
    let mut current: Option<&str> = None;
    for f in sorted {
        if current != Some(f.file.as_str()) {
            current = Some(f.file.as_str());
            lines.push(format!("  {}", f.file));
        }
        lines.push(format!(
            "    L{}  {}  — {}",
            f.line, f.pattern_id, f.description
        ));
    }
    lines.push(String::new());
    lines.push("  Note: diagnostic hints for human review, not security verdicts.".to_string());
    lines.join("\n")
}
