//! Python structure: functions (qualname, length, nesting, body hash) and scope lookup.
//!
//! PARITY: `scripts/code_health/py_structure.py` @ a6d60ed (228 LOC).
//!
//! Cyclomatic complexity comes from ruff upstream; everything else here is
//! measured from the source: qualnames with `#2` dedup, decorator-aware spans,
//! child-adjusted `FUNC_LINES`, `NESTING` from physical `else:` blocks
//! (`elif` does not nest), name-independent `body_hash`, and the innermost
//! scope lookup.
//!
//! DOCUMENTED DIVERGENCES (no new deps, so no Python `ast`):
//! - The tree is an indentation parser over `\n` lines (`\r\n` normalized,
//!   matching `code_health_measure`): tabs expand to 8, blank and `#`
//!   comment-only lines never open, close, or extend a span.
//! - `TryStar` (`except*`) rides on the same `try:`/`except` lines; there is
//!   no separate `try*:` opener in valid source.
//! - Same-line compound suites (`def f(): if x: ...`) are `SyntaxError` in
//!   Python, so nesting counts only block openers that start their own line.
//! - `body_hash` normalizes by stripping `#` comments (outside strings) and
//!   blanking self-references outside strings; string contents are kept but
//!   never blanked. Whitespace inside a line is preserved, so a pure
//!   reformat changes the hash where the AST dump would not.
//! - `lambda` and comprehensions are searched as own scope (they are not
//!   excluded as nested scopes); nested `def`/`class` suites are excluded
//!   when they bind the outer name, matching the upstream `_own_scope` rule
//!   for the tested shapes.
//! - `measure_structure` is infallible best-effort: upstream `ast.parse`
//!   raises `SyntaxError`, which the `measure` caller owns fail-closed. Here
//!   an unparseable region simply yields fewer units; `FILE_LINES` is still
//!   set from the split text.

use std::collections::{HashMap, HashSet};

use sha1::{Digest, Sha1};

/// Scope label for module-level lines, mirroring `model.MODULE_SCOPE`.
pub const MODULE_SCOPE: &str = "<module>";

/// One def/class span: 1-based inclusive `[start, end]` plus its qualname.
///
/// PARITY: `Span` dataclass (`start`, `end`, `qualname`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub qualname: String,
}

impl Span {
    pub fn new(start: usize, end: usize, qualname: impl Into<String>) -> Self {
        Self {
            start,
            end,
            qualname: qualname.into(),
        }
    }
}

/// One function/class unit.
///
/// PARITY: `model.Unit` restricted to what `py_structure` fills: `qualname`,
/// `line` (the `def`/`class` line, not the first decorator), `metrics`
/// (`FUNC_LINES`/`NESTING` for functions, empty for classes), `body_hash`,
/// `parent` (nearest enclosing function), `end_line`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub qualname: String,
    pub line: usize,
    pub metrics: HashMap<String, i64>,
    pub body_hash: String,
    pub parent: Option<String>,
    pub end_line: Option<usize>,
}

/// Minimal file measure owned by this module.
///
/// PARITY: the `model.FileMeasure` fields `py_structure` touches (`lines`,
/// `units`, `metrics["FILE_LINES"]`). The full counter/hit tables live in the
/// `measure` port; this struct stays local so the module builds without it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileMeasure {
    pub path: String,
    pub metrics: HashMap<String, i64>,
    pub units: HashMap<String, Unit>,
    pub lines: Vec<String>,
}

impl FileMeasure {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            ..Default::default()
        }
    }
}

/// Innermost enclosing def/class qualname for a 1-based line.
///
/// PARITY: `ScopeIndex.scope` (sorted spans, `bisect_right`, smallest span
/// wins on ties).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeIndex {
    spans: Vec<Span>,
    starts: Vec<usize>,
}

impl ScopeIndex {
    pub fn new(mut spans: Vec<Span>) -> Self {
        spans.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
        let starts = spans.iter().map(|s| s.start).collect();
        Self { spans, starts }
    }

    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    pub fn scope(&self, line: usize) -> &str {
        let mut hi = self.starts.len();
        let mut lo = 0usize;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.starts[mid] <= line {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut best = MODULE_SCOPE;
        let mut best_size: Option<usize> = None;
        for span in self.spans.iter().take(lo) {
            if span.start <= line && line <= span.end {
                let size = span.end - span.start;
                if best_size.is_none_or(|b| size <= b) {
                    best = span.qualname.as_str();
                    best_size = Some(size);
                }
            }
        }
        best
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Blank,
    Comment,
    Decorator,
    Def,
    AsyncDef,
    Class,
    If,
    Elif,
    Else,
    For,
    While,
    Try,
    Except,
    Finally,
    With,
    Match,
    Case,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LineInfo {
    indent: usize,
    stripped: String,
    kind: LineKind,
    is_blank: bool,
    is_comment: bool,
    def_name: Option<String>,
}

fn split_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();
    if text.ends_with('\n') && out.last().is_some_and(|s| s.is_empty()) {
        out.pop();
    }
    out
}

fn indent_width(line: &str) -> usize {
    let mut col = 0usize;
    for ch in line.chars() {
        match ch {
            ' ' => col += 1,
            '\t' => col += 8 - (col % 8),
            _ => break,
        }
    }
    col
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn parse_ident(s: &str) -> Option<(String, &str)> {
    let mut chars = s.char_indices();
    let Some((_, first)) = chars.next() else {
        return None;
    };
    if !is_ident_start(first) {
        return None;
    }
    let mut end = first.len_utf8();
    for (i, c) in chars {
        if is_ident_char(c) {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    Some((s[..end].to_string(), &s[end..]))
}

fn after_kw(s: &str, kw: &str) -> Option<String> {
    if !s.starts_with(kw) {
        return None;
    }
    let rest = &s[kw.len()..];
    if rest.is_empty() {
        return Some(String::new());
    }
    let c = rest.chars().next().unwrap();
    if matches!(c, ' ' | '\t' | '(' | ':' | '#' | '"' | '\'') {
        return Some(rest.to_string());
    }
    None
}

fn starts_kw(s: &str, kw: &str) -> bool {
    after_kw(s, kw).is_some()
}

fn parse_def_name(s: &str) -> Option<(String, bool)> {
    if let Some(rest) = after_kw(s, "def") {
        let t = rest.trim_start_matches([' ', '\t']);
        if let Some((name, _)) = parse_ident(t) {
            return Some((name, false));
        }
        return None;
    }
    if let Some(rest) = after_kw(s, "async") {
        let t = rest.trim_start_matches([' ', '\t']);
        if let Some(rr) = after_kw(t, "def") {
            let u = rr.trim_start_matches([' ', '\t']);
            if let Some((name, _)) = parse_ident(u) {
                return Some((name, true));
            }
        }
    }
    None
}

fn parse_class_name(s: &str) -> Option<String> {
    after_kw(s, "class").and_then(|rest| {
        let t = rest.trim_start_matches([' ', '\t']);
        parse_ident(t).map(|(n, _)| n)
    })
}

fn classify(stripped: &str) -> (LineKind, Option<String>, bool) {
    if stripped.is_empty() {
        return (LineKind::Blank, None, false);
    }
    if stripped.starts_with('#') {
        return (LineKind::Comment, None, false);
    }
    if stripped.starts_with('@') {
        return (LineKind::Decorator, None, false);
    }
    if let Some((name, is_async)) = parse_def_name(stripped) {
        return (
            if is_async {
                LineKind::AsyncDef
            } else {
                LineKind::Def
            },
            Some(name),
            is_async,
        );
    }
    if let Some(name) = parse_class_name(stripped) {
        return (LineKind::Class, Some(name), false);
    }
    if starts_kw(stripped, "elif") {
        return (LineKind::Elif, None, false);
    }
    if starts_kw(stripped, "if") {
        return (LineKind::If, None, false);
    }
    if starts_kw(stripped, "else") {
        return (LineKind::Else, None, false);
    }
    if starts_kw(stripped, "async") {
        let t = stripped["async".len()..].trim_start_matches([' ', '\t']);
        if starts_kw(t, "for") {
            return (LineKind::For, None, false);
        }
        if starts_kw(t, "with") {
            return (LineKind::With, None, false);
        }
    }
    if starts_kw(stripped, "for") {
        return (LineKind::For, None, false);
    }
    if starts_kw(stripped, "while") {
        return (LineKind::While, None, false);
    }
    if starts_kw(stripped, "try") {
        return (LineKind::Try, None, false);
    }
    if stripped.starts_with("except*") {
        return (LineKind::Except, None, false);
    }
    if starts_kw(stripped, "except") {
        return (LineKind::Except, None, false);
    }
    if starts_kw(stripped, "finally") {
        return (LineKind::Finally, None, false);
    }
    if starts_kw(stripped, "with") {
        return (LineKind::With, None, false);
    }
    if starts_kw(stripped, "match") {
        return (LineKind::Match, None, false);
    }
    if starts_kw(stripped, "case") {
        return (LineKind::Case, None, false);
    }
    (LineKind::Other, None, false)
}

fn analyze(lines: &[String]) -> Vec<LineInfo> {
    lines
        .iter()
        .map(|l| {
            let indent = indent_width(l);
            let stripped = l.trim_start_matches([' ', '\t']).to_string();
            let (kind, def_name, _) = classify(&stripped);
            let is_blank = stripped.is_empty();
            let is_comment = !is_blank && stripped.starts_with('#');
            LineInfo {
                indent,
                stripped,
                kind,
                is_blank,
                is_comment,
                def_name,
            }
        })
        .collect()
}

fn is_code(info: &LineInfo) -> bool {
    !info.is_blank && !info.is_comment
}

fn decorator_start(def_idx: usize, infos: &[LineInfo]) -> usize {
    let mut first = def_idx + 1;
    let mut j = def_idx as isize - 1;
    while j >= 0 {
        let info = &infos[j as usize];
        if info.kind == LineKind::Decorator {
            first = j as usize + 1;
            j -= 1;
        } else if info.is_blank || info.is_comment {
            j -= 1;
        } else {
            break;
        }
    }
    first
}

fn find_end(def_idx: usize, def_indent: usize, infos: &[LineInfo]) -> usize {
    let mut end = def_idx + 1;
    for k in (def_idx + 1)..infos.len() {
        let info = &infos[k];
        if info.is_blank || info.is_comment {
            continue;
        }
        if info.indent <= def_indent {
            break;
        }
        end = k + 1;
    }
    end
}

/// Byte index where a `#` comment starts (outside strings), or `line.len()`.
fn comment_start(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut quote: Option<(u8, bool)> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some((q, triple)) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if triple {
                if i + 2 < bytes.len() && bytes[i] == q && bytes[i + 1] == q && bytes[i + 2] == q {
                    quote = None;
                    i += 3;
                    continue;
                }
                i += 1;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'\'' || b == b'"' {
            if i + 2 < bytes.len() && bytes[i + 1] == b && bytes[i + 2] == b {
                quote = Some((b, true));
                i += 3;
            } else {
                quote = Some((b, false));
                i += 1;
            }
            continue;
        }
        if b == b'#' {
            return i;
        }
        i += 1;
    }
    line.len()
}

fn code_part(line: &str) -> &str {
    let idx = comment_start(line);
    &line[..idx]
}

/// Find `name` as a whole word outside strings in `code` from `from`.
/// Returns the byte range. `preceded_by_dot` is left for the caller to check.
fn find_word(code: &str, name: &str, from: usize) -> Option<(usize, usize)> {
    let cb = code.as_bytes();
    let nb = name.as_bytes();
    if nb.is_empty() || from >= cb.len() {
        return None;
    }
    let mut i = from;
    let mut quote: Option<(u8, bool)> = None;
    while i < cb.len() {
        let b = cb[i];
        if let Some((q, triple)) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if triple {
                if i + 2 < cb.len() && cb[i] == q && cb[i + 1] == q && cb[i + 2] == q {
                    quote = None;
                    i += 3;
                    continue;
                }
                i += 1;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'\'' || b == b'"' {
            if i + 2 < cb.len() && cb[i + 1] == b && cb[i + 2] == b {
                quote = Some((b, true));
                i += 3;
            } else {
                quote = Some((b, false));
                i += 1;
            }
            continue;
        }
        if i + nb.len() <= cb.len()
            && &cb[i..i + nb.len()] == nb
            && (i == 0 || !(cb[i - 1].is_ascii_alphanumeric() || cb[i - 1] == b'_'))
            && (i + nb.len() == cb.len()
                || !(cb[i + nb.len()].is_ascii_alphanumeric() || cb[i + nb.len()] == b'_'))
        {
            return Some((i, i + nb.len()));
        }
        i += 1;
    }
    None
}

fn prev_non_space(code: &str, idx: usize) -> Option<char> {
    code[..idx].chars().rev().find(|c| *c != ' ' && *c != '\t')
}

fn next_non_space(code: &str, idx: usize) -> &str {
    let mut s = &code[idx..];
    while s.starts_with(' ') || s.starts_with('\t') {
        s = &s[1..];
    }
    s
}

fn is_store_after(rest: &str) -> bool {
    if rest.starts_with(":=") {
        return true;
    }
    if rest.starts_with("//=") || rest.starts_with("**=") || rest.starts_with(">>=") || rest.starts_with("<<=") {
        return true;
    }
    if rest.starts_with("==") {
        return false;
    }
    if rest.starts_with('=') {
        return true;
    }
    for op in ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "@="] {
        if rest.starts_with(op) {
            return true;
        }
    }
    if rest.starts_with("<=") || rest.starts_with(">=") {
        return false;
    }
    false
}

fn parse_call_params(params_text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in params_text.split(',') {
        let p = part.trim().trim_start_matches('*');
        let p = p.split(':').next().unwrap_or(p).trim();
        let p = p.split('=').next().unwrap_or(p).trim();
        if let Some((id, _)) = parse_ident(p) {
            out.push(id);
        }
    }
    out
}

fn def_params(line_code: &str) -> Vec<String> {
    let Some(open) = line_code.find('(') else {
        return Vec::new();
    };
    let mut depth = 0usize;
    let mut close = None;
    for (i, c) in line_code[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(close) = close else {
        return Vec::new();
    };
    parse_call_params(&line_code[open + 1..close])
}

fn import_binds(code: &str, name: &str) -> bool {
    let t = code.trim_start();
    if let Some(rest) = t.strip_prefix("import ") {
        let rest = rest.trim();
        for part in rest.split(',') {
            let part = part.trim();
            let alias = part.split_whitespace().collect::<Vec<_>>();
            if alias.len() >= 3 && alias[alias.len() - 2] == "as" {
                if alias[alias.len() - 1] == name {
                    return true;
                }
                continue;
            }
            let base = part.split('.').next().unwrap_or(part).trim();
            let base = base.split_whitespace().next().unwrap_or(base);
            if base == name {
                return true;
            }
        }
        return false;
    }
    if let Some(rest) = t.strip_prefix("from ") {
        if let Some(idx) = rest.find(" import ") {
            let items = &rest[idx + " import ".len()..];
            let items = items.split(';').next().unwrap_or(items);
            for part in items.trim().trim_matches(|c| c == '(' || c == ')').split(',') {
                let part = part.trim();
                let alias = part.split_whitespace().collect::<Vec<_>>();
                if alias.len() >= 3 && alias[alias.len() - 2] == "as" {
                    if alias[alias.len() - 1] == name {
                        return true;
                    }
                    continue;
                }
                let first = alias.first().copied().unwrap_or("");
                if first == name {
                    return true;
                }
            }
        }
        return false;
    }
    false
}

fn for_binds(code: &str, name: &str) -> bool {
    let t = code.trim_start();
    let targets = if let Some(r) = t.strip_prefix("for ") {
        r
    } else if let Some(r) = t.strip_prefix("async for ") {
        r
    } else {
        return false;
    };
    let Some(in_idx) = targets.find(" in ") else {
        return false;
    };
    let lhs = targets[..in_idx].trim().trim_matches(|c| c == '(' || c == ')').trim();
    for part in lhs.split(',') {
        let p = part.trim().trim_start_matches('*').trim();
        if p == name {
            return true;
        }
    }
    false
}

fn as_binds(code: &str, name: &str) -> bool {
    let mut i = 0usize;
    while let Some((s, e)) = find_word(code, "as", i) {
        let before_ok = s == 0
            || {
                let pb = code.as_bytes()[s - 1];
                !(pb.is_ascii_alphanumeric() || pb == b'_')
            };
        if before_ok {
            let after = next_non_space(code, e);
            if after == name
                || after.starts_with(&format!("{name} "))
                || after.starts_with(&format!("{name}\t"))
                || after.starts_with(&format!("{name},"))
                || after.starts_with(&format!("{name}:"))
                || after.starts_with(&format!("{name}="))
                || after.starts_with(&format!("{name}#"))
            {
                return true;
            }
        }
        i = e;
    }
    false
}

fn global_binds(code: &str, name: &str) -> bool {
    let t = code.trim_start();
    for kw in ["global ", "global\t", "nonlocal ", "nonlocal\t"] {
        if let Some(rest) = t.strip_prefix(kw) {
            for part in rest.split(',') {
                if part.trim() == name {
                    return true;
                }
            }
        }
    }
    if t == "global" || t == "nonlocal" {
        return false;
    }
    false
}

fn bare_assign_binds(code: &str, name: &str) -> bool {
    let mut i = 0usize;
    while let Some((s, e)) = find_word(code, name, i) {
        if let Some(pc) = prev_non_space(code, s) {
            if pc == '.' {
                i = e;
                continue;
            }
        }
        let rest = next_non_space(code, e);
        if is_store_after(rest) {
            return true;
        }
        if rest.starts_with(':') {
            return true;
        }
        i = e;
    }
    false
}

fn line_binds(code: &str, stripped: &str, kind: LineKind, def_name: Option<&str>, name: &str) -> bool {
    match kind {
        LineKind::Def | LineKind::AsyncDef | LineKind::Class => {
            if def_name == Some(name) {
                return true;
            }
            if kind != LineKind::Class {
                for p in def_params(code) {
                    if p == name {
                        return true;
                    }
                }
            }
            return false;
        }
        _ => {}
    }
    if global_binds(code, name) {
        return true;
    }
    if import_binds(code, name) {
        return true;
    }
    if for_binds(code, name) {
        return true;
    }
    if as_binds(code, name) {
        return true;
    }
    if stripped.starts_with(name)
        && {
            let rest = &stripped[name.len()..];
            rest.is_empty()
                || rest.starts_with(':')
                || rest.starts_with(' ')
                || rest.starts_with('\t')
                || rest.starts_with(',')
        }
        && {
            let rest = next_non_space(stripped, name.len());
            rest.starts_with(':')
        }
    {
        return true;
    }
    bare_assign_binds(code, name)
}

struct RawUnit {
    idx: usize,
    name: String,
    is_func: bool,
    line: usize,
    first: usize,
    end: usize,
    indent: usize,
}

fn collect_raw(infos: &[LineInfo]) -> Vec<RawUnit> {
    let mut out = Vec::new();
    for (i, info) in infos.iter().enumerate() {
        let is_func = matches!(info.kind, LineKind::Def | LineKind::AsyncDef);
        let is_class = info.kind == LineKind::Class;
        if !is_func && !is_class {
            continue;
        }
        let name = info.def_name.clone().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let first = decorator_start(i, infos);
        let end = find_end(i, info.indent, infos);
        out.push(RawUnit {
            idx: i,
            name,
            is_func,
            line: i + 1,
            first,
            end,
            indent: info.indent,
        });
    }
    out
}

fn unit_binds_outer(
    unit_first: usize,
    unit_end: usize,
    unit_idx: usize,
    raws: &[RawUnit],
    lines: &[String],
    infos: &[LineInfo],
    name: &str,
) -> bool {
    let mut nested: Vec<(usize, usize, String)> = Vec::new();
    for r in raws.iter() {
        if r.line < unit_first || r.line > unit_end {
            continue;
        }
        if r.idx == unit_idx {
            continue;
        }
        nested.push((r.idx, r.end, r.name.clone()));
    }
    nested.sort_by_key(|(i, _, _)| *i);
    let mut direct: Vec<(usize, usize, String)> = Vec::new();
    for (ni, ne, nn) in nested {
        let mut enclosed = false;
        for (di, de, _) in direct.iter() {
            if ni > *di && ni < *de {
                enclosed = true;
                break;
            }
        }
        if enclosed {
            continue;
        }
        if nn == name {
            return true;
        }
        direct.push((ni, ne, nn));
    }
    for idx in (unit_first - 1)..unit_end {
        if idx == unit_idx {
            continue;
        }
        let mut in_nested = false;
        for (di, de, _) in direct.iter() {
            if idx > *di && idx + 1 <= *de {
                in_nested = true;
                break;
            }
        }
        if in_nested {
            continue;
        }
        if idx == unit_idx {
            continue;
        }
        let info = &infos[idx];
        if !is_code(info) {
            continue;
        }
        if matches!(info.kind, LineKind::Def | LineKind::AsyncDef | LineKind::Class) {
            continue;
        }
        let code = code_part(&lines[idx]);
        if line_binds(code, &info.stripped, info.kind, info.def_name.as_deref(), name) {
            return true;
        }
    }
    if raws.iter().any(|r| r.idx == unit_idx && r.is_func) {
        let code = code_part(&lines[unit_idx]);
        for p in def_params(code) {
            if p == name {
                return true;
            }
        }
    }
    false
}

fn blank_code_line(code: &str, name: &str) -> String {
    let t = code.trim_start();
    if t.starts_with("import ") || t.starts_with("from ") {
        return code.to_string();
    }
    let cb = code.as_bytes();
    let mut out = String::with_capacity(code.len());
    let mut i = 0usize;
    let mut quote: Option<(u8, bool)> = None;
    while i < cb.len() {
        let b = cb[i];
        if let Some((q, triple)) = quote {
            out.push(b as char);
            if b == b'\\' {
                if i + 1 < cb.len() {
                    out.push(cb[i + 1] as char);
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }
            if triple {
                if i + 2 < cb.len() && cb[i] == q && cb[i + 1] == q && cb[i + 2] == q {
                    out.push(q as char);
                    out.push(q as char);
                    quote = None;
                    i += 3;
                    continue;
                }
                i += 1;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'\'' || b == b'"' {
            if i + 2 < cb.len() && cb[i + 1] == b && cb[i + 2] == b {
                quote = Some((b, true));
                out.push(b as char);
                out.push(b as char);
                out.push(b as char);
                i += 3;
            } else {
                quote = Some((b, false));
                out.push(b as char);
                i += 1;
            }
            continue;
        }
        let rem = &code[i..];
        let mut handled = false;
        for recv in ["self", "cls"] {
            if rem == recv
                || rem.starts_with(&format!("{recv} "))
                || rem.starts_with(&format!("{recv}\t"))
                || rem.starts_with(&format!("{recv}."))
            {
                let word_ok = if i == 0 {
                    true
                } else {
                    let pb = cb[i - 1];
                    !(pb.is_ascii_alphanumeric() || pb == b'_')
                };
                if word_ok {
                    let mut j = i + recv.len();
                    while j < cb.len() && (cb[j] == b' ' || cb[j] == b'\t') {
                        j += 1;
                    }
                    if j < cb.len() && cb[j] == b'.' {
                        j += 1;
                        while j < cb.len() && (cb[j] == b' ' || cb[j] == b'\t') {
                            j += 1;
                        }
                        if j + name.len() <= cb.len()
                            && &cb[j..j + name.len()] == name.as_bytes()
                            && (j == 0
                                || !(cb[j - 1].is_ascii_alphanumeric() || cb[j - 1] == b'_'))
                            && (j + name.len() == cb.len()
                                || !(cb[j + name.len()].is_ascii_alphanumeric()
                                    || cb[j + name.len()] == b'_'))
                        {
                            let rest = next_non_space(code, j + name.len());
                            if !is_store_after(rest) && !rest.starts_with(':') && !rest.starts_with(',') {
                                out.push_str(recv);
                                out.push('.');
                                i = j + name.len();
                                handled = true;
                                break;
                            }
                        }
                    }
                }
            }
        }
        if handled {
            continue;
        }
        if rem.len() >= name.len()
            && rem.starts_with(name)
            && (i == 0 || !(cb[i - 1].is_ascii_alphanumeric() || cb[i - 1] == b'_'))
            && (i + name.len() == cb.len()
                || !(cb[i + name.len()].is_ascii_alphanumeric() || cb[i + name.len()] == b'_'))
        {
            if let Some(pc) = prev_non_space(code, i) {
                if pc == '.' {
                    out.push_str(name);
                    i += name.len();
                    continue;
                }
            }
            let rest = next_non_space(code, i + name.len());
            if is_store_after(rest) || rest.starts_with(':') || rest.starts_with(',') {
                out.push_str(name);
                i += name.len();
                continue;
            }
            i += name.len();
            continue;
        }
        out.push(b as char);
        i += 1;
    }
    out
}

/// Name-independent hash for one unit.
///
/// PARITY: `body_hash` — the declared name is dropped once, self-references
/// (`name`, `self.name`, `cls.name`) are blanked unless the unit's own scope
/// rebinds the name, then SHA-1 over the dump, first 16 hex chars. Here the
/// "dump" is the comment-stripped, self-blanked source slice.
pub fn body_hash(unit_text: &str, name: &str) -> String {
    if name.is_empty() {
        return sha1_hex16(unit_text.as_bytes());
    }
    let lines = split_lines(unit_text);
    if lines.is_empty() {
        return sha1_hex16(b"");
    }
    let infos = analyze(&lines);
    let raws = collect_raw(&infos);
    let outer_idx = raws.iter().map(|r| r.idx).min().unwrap_or(usize::MAX);
    let binds = if outer_idx == usize::MAX {
        false
    } else {
        unit_binds_outer(1, lines.len(), outer_idx, &raws, &lines, &infos, name)
    };
    let mut norm: Vec<String> = Vec::new();
    let mut first_done = false;
    for (idx, line) in lines.iter().enumerate() {
        let code = code_part(line).to_string();
        if !first_done {
            if let Some((s, e)) = find_word(&code, name, 0) {
                let is_def = infos
                    .get(idx)
                    .is_some_and(|info| matches!(info.kind, LineKind::Def | LineKind::AsyncDef | LineKind::Class));
                if is_def {
                    let mut nb = code.clone();
                    nb.replace_range(s..e, "");
                    if binds {
                        norm.push(nb);
                    } else {
                        norm.push(blank_code_line(&nb, name));
                    }
                    first_done = true;
                    continue;
                }
            }
        }
        if binds {
            norm.push(code);
        } else {
            norm.push(blank_code_line(&code, name));
        }
    }
    if !first_done {
        let mut joined = norm.join("\n");
        if let Some(pos) = joined.find(name) {
            joined.replace_range(pos..pos + name.len(), "");
        }
        return sha1_hex16(joined.as_bytes());
    }
    sha1_hex16(norm.join("\n").as_bytes())
}

fn sha1_hex16(data: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(data);
    hex::encode(h.finalize())[..16].to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenKind {
    If,
    For,
    While,
    Try,
    With,
    Match,
}

/// Nesting depth of a function body (block statements only).
///
/// PARITY: `nesting_depth` — nested `def`/`class` bodies do not count, `elif`
/// at the same indent does not add depth, `else:`/`except:`/`finally:` ride
/// on their opener, and `case:` rides on its `match:`.
pub fn nesting_depth_text(body_lines: &[String]) -> usize {
    let infos = analyze(body_lines);
    compute_nesting(&infos)
}

fn compute_nesting(infos: &[LineInfo]) -> usize {
    let mut stack: Vec<(usize, OpenKind)> = Vec::new();
    let mut deepest = 0usize;
    let mut i = 0usize;
    while i < infos.len() {
        let info = &infos[i];
        if info.is_blank || info.is_comment {
            i += 1;
            continue;
        }
        if matches!(info.kind, LineKind::Def | LineKind::AsyncDef | LineKind::Class) {
            while stack.last().is_some_and(|(ind, _)| *ind >= info.indent) {
                stack.pop();
            }
            let end = find_end(i, info.indent, infos);
            i = end;
            continue;
        }
        match info.kind {
            LineKind::If => {
                while stack.last().is_some_and(|(ind, _)| *ind >= info.indent) {
                    stack.pop();
                }
                stack.push((info.indent, OpenKind::If));
                deepest = deepest.max(stack.len());
            }
            LineKind::For => {
                while stack.last().is_some_and(|(ind, _)| *ind >= info.indent) {
                    stack.pop();
                }
                stack.push((info.indent, OpenKind::For));
                deepest = deepest.max(stack.len());
            }
            LineKind::While => {
                while stack.last().is_some_and(|(ind, _)| *ind >= info.indent) {
                    stack.pop();
                }
                stack.push((info.indent, OpenKind::While));
                deepest = deepest.max(stack.len());
            }
            LineKind::Try => {
                while stack.last().is_some_and(|(ind, _)| *ind >= info.indent) {
                    stack.pop();
                }
                stack.push((info.indent, OpenKind::Try));
                deepest = deepest.max(stack.len());
            }
            LineKind::With => {
                while stack.last().is_some_and(|(ind, _)| *ind >= info.indent) {
                    stack.pop();
                }
                stack.push((info.indent, OpenKind::With));
                deepest = deepest.max(stack.len());
            }
            LineKind::Match => {
                while stack.last().is_some_and(|(ind, _)| *ind >= info.indent) {
                    stack.pop();
                }
                stack.push((info.indent, OpenKind::Match));
                deepest = deepest.max(stack.len());
            }
            LineKind::Elif => {
                while stack.last().is_some_and(|(ind, _)| *ind > info.indent) {
                    stack.pop();
                }
                deepest = deepest.max(stack.len());
            }
            LineKind::Else => {
                while stack.last().is_some_and(|(ind, _)| *ind > info.indent) {
                    stack.pop();
                }
                deepest = deepest.max(stack.len());
            }
            LineKind::Except | LineKind::Finally => {
                while stack.last().is_some_and(|(ind, _)| *ind > info.indent) {
                    stack.pop();
                }
                deepest = deepest.max(stack.len());
            }
            LineKind::Case => {
                while stack.last().is_some_and(|(ind, _)| *ind >= info.indent) {
                    stack.pop();
                }
                deepest = deepest.max(stack.len());
            }
            _ => {
                while stack.last().is_some_and(|(ind, _)| *ind >= info.indent) {
                    stack.pop();
                }
                deepest = deepest.max(stack.len());
            }
        }
        i += 1;
    }
    deepest
}

/// Measure one Python file's structure into `fm`.
///
/// PARITY: `measure_structure(fm, tree)` — fills `fm.units`, adjusts
/// `FUNC_LINES` for nested functions, sets `fm.metrics["FILE_LINES"]`, and
/// returns the scope index. `source` is the file text; `fm.lines` is replaced
/// with its split lines.
pub fn measure_structure(fm: &mut FileMeasure, source: &str) -> ScopeIndex {
    let lines = split_lines(source);
    fm.lines = lines.clone();
    fm.metrics.insert("FILE_LINES".to_string(), fm.lines.len() as i64);
    let infos = analyze(&lines);
    let raws = collect_raw(&infos);
    let mut seen: HashSet<String> = HashSet::new();
    let mut scope_stack: Vec<(String, usize, String, bool)> = Vec::new();
    let mut qualified: Vec<(RawUnit, String, Option<String>)> = Vec::new();
    for r in raws {
        while scope_stack.last().is_some_and(|(_, ind, _, _)| *ind >= r.indent) {
            scope_stack.pop();
        }
        let base = if scope_stack.is_empty() {
            r.name.clone()
        } else {
            format!(
                "{}.{}",
                scope_stack
                    .iter()
                    .map(|(s, _, _, _)| s.as_str())
                    .collect::<Vec<_>>()
                    .join("."),
                r.name
            )
        };
        let mut qual = base.clone();
        let mut n = 1usize;
        while seen.contains(&qual) {
            n += 1;
            qual = format!("{base}#{n}");
        }
        seen.insert(qual.clone());
        let short = qual.rsplit('.').next().unwrap_or(&qual).to_string();
        let parent = scope_stack
            .iter()
            .rev()
            .find(|(_, _, _, is_f)| *is_f)
            .map(|(_, _, q, _)| q.clone());
        scope_stack.push((short, r.indent, qual.clone(), r.is_func));
        qualified.push((r, qual, parent));
    }
    let mut units: HashMap<String, Unit> = HashMap::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut total_lines: HashMap<String, usize> = HashMap::new();
    for (r, qual, parent) in qualified.iter() {
        let unit_slice = lines[(r.first - 1)..r.end].join("\n");
        let hash = body_hash(&unit_slice, &r.name);
        spans.push(Span::new(r.first, r.end, qual.clone()));
        if r.is_func {
            let total = r.end - r.first + 1;
            total_lines.insert(qual.clone(), total);
            let body_lines: Vec<String> = lines
                .iter()
                .skip(r.idx + 1)
                .take(r.end - (r.idx + 1))
                .cloned()
                .collect();
            let nesting = nesting_depth_text(&body_lines) as i64;
            let mut metrics = HashMap::new();
            metrics.insert("FUNC_LINES".to_string(), total as i64);
            metrics.insert("NESTING".to_string(), nesting);
            units.insert(
                qual.clone(),
                Unit {
                    qualname: qual.clone(),
                    line: r.line,
                    metrics,
                    body_hash: hash,
                    parent: parent.clone(),
                    end_line: Some(r.end),
                },
            );
        } else {
            units.insert(
                qual.clone(),
                Unit {
                    qualname: qual.clone(),
                    line: r.line,
                    metrics: HashMap::new(),
                    body_hash: hash,
                    parent: parent.clone(),
                    end_line: Some(r.end),
                },
            );
        }
    }
    for (qual, unit) in units.clone().into_iter() {
        if let Some(p) = unit.parent.clone() {
            if total_lines.contains_key(&qual) {
                if let Some(parent) = units.get_mut(&p) {
                    if let Some(t) = total_lines.get(&qual) {
                        let cur = parent.metrics.get("FUNC_LINES").copied().unwrap_or(0);
                        parent.metrics.insert("FUNC_LINES".to_string(), cur - (*t as i64));
                    }
                }
            }
        }
    }
    fm.units = units;
    ScopeIndex::new(spans)
}

mod hex {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    pub fn encode(bytes: impl AsRef<[u8]>) -> String {
        let mut s = String::with_capacity(bytes.as_ref().len() * 2);
        for b in bytes.as_ref() {
            s.push(DIGITS[(b >> 4) as usize] as char);
            s.push(DIGITS[(b & 0xf) as usize] as char);
        }
        s
    }
}
