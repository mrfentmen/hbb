//! HX014 private API-error predicate, ported from
//! `scripts/code_health/py_rules_error_predicate.py` @ a6d60ed.
//!
//! Upstream flags a `def` / `async def` / `lambda` that decides from an
//! exception parameter's status code or text: `exc.response.status_code`,
//! `getattr(exc, 'status_code', ...)`, an `in` / `not in` test against
//! `str(exc)` / `repr(exc)` (plus `.lower()` / `.upper()` / `.casefold()` /
//! `.strip()` chains through up to four rounds of text locals), or a
//! `startswith` / `endswith` / `search` / `match` / `fullmatch` /
//! `_contains_any` call with a text-derived receiver or argument.
//!
//! An exception parameter is one whose annotation names an `*Exception` /
//! `*Error` type (never `ClassifiedError`) or, unannotated, whose name is
//! `exc`, `err`, `error`, `e`, `ex`, `exception`, or ends in `_err` /
//! `_error` / `_exc`.
//!
//! The entry point is [`find_private_error_predicates`], which takes Python
//! source and returns the sorted, de-duplicated 1-based line numbers of the
//! offending lines.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream walks a canonical Python AST; this works over logical source
//!   lines (bracket continuations joined, `;` split) with no Python parser in
//!   Rust. A probe whose receiver and comparator sit on different logical
//!   lines can miss.
//! - Upstream resolves import aliases (`from re import search as s` still
//!   matches `search`); this matches the call's leaf name only, so an aliased
//!   probe import misses. Unaliased and attribute calls match exactly.
//! - Path scoping (`agent/auxiliary*.py`, `agent/context_compressor*.py`,
//!   `agent/turn_*.py`) and the grandfather ratchet live in the engine
//!   (`config.py`, `py_rules.CHECKERS`), not this leaf.

use std::collections::BTreeSet;

use once_cell::sync::Lazy;
use regex::Regex;

/// Rule id in `scripts/code_health/config.py`.
pub const RULE_ID: &str = "HX014";

/// Probe call leaf names (`_PROBES` upstream).
const PROBE_LEAVES: &str = "startswith|endswith|search|match|fullmatch|_contains_any";

static EXC_NAME_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:exc|err|error|e|ex|exception|\w+_(?:err|error|exc))$")
        .expect("exception parameter name pattern")
});
static EXC_TYPE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^[\w.]*(?:Exception|Error)\]?(?:\|None)?$").expect("exception annotation pattern")
});
static DEF_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[ \t]*(?:async[ \t]+)?def[ \t]+[A-Za-z_]").expect("def pattern"));
static CLASS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[ \t]*class[ \t]+[A-Za-z_]").expect("class pattern"));
static LAMBDA_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?:^|[^0-9A-Za-z_.])lambda[\s:]").expect("lambda pattern"));
static WALRUS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"([A-Za-z_]\w*)\s*:=\s*(.+)$").expect("walrus pattern"));
static METHOD_PROBE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(r"\.\s*(?:{PROBE_LEAVES})\s*\(")).expect("method probe pattern")
});
static BARE_PROBE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(r"(?:^|[^0-9A-Za-z_.])(?:{PROBE_LEAVES})\s*\("))
        .expect("bare probe pattern")
});
static GETATTR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?:^|[^0-9A-Za-z_.])getattr\s*\(").expect("getattr pattern"));
static IN_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\bnot\s+in\b|\bin\b").expect("in pattern"));
static LOOP_FOR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\bfor\s+\S").expect("loop for pattern"));
static CHAIN_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\.\s*(?:lower|upper|casefold|strip)\s*\(\s*\)\s*$").expect("chain pattern")
});
static STR_REPR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:str|repr)\s*\(\s*(.*)\s*\)$").expect("str/repr pattern"));
static IDENT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[A-Za-z_]\w*$").expect("identifier pattern"));

/// A string literal found while masking: byte offsets in the masked text plus
/// the raw (unmasked) content. Offsets line up because masking preserves
/// length.
struct Literal {
    start: usize,
    end: usize,
    content: String,
}

struct Masked {
    text: String,
    literals: Vec<Literal>,
}

/// Masks Python source: string contents become spaces, comments become
/// trailing spaces. Quotes, brackets, `;`, and code survive, so byte offsets
/// still line up with the raw text. Triple-quote state carries across calls.
#[derive(Default)]
struct Masker {
    triple: Option<u8>,
}

impl Masker {
    fn mask(&mut self, input: &str) -> Masked {
        let b = input.as_bytes();
        let n = b.len();
        let mut out = vec![b' '; n];
        let mut literals = Vec::new();
        let mut i = 0;
        let mut quote = 0u8;
        let mut lit_start: Option<usize> = None;
        while i < n {
            let c = b[i];
            if c >= 0x80 {
                out[i] = c;
                i += 1;
                continue;
            }
            if let Some(t) = self.triple {
                if c == t && i + 2 < n && b[i + 1] == t && b[i + 2] == t {
                    out[i] = t;
                    out[i + 1] = t;
                    out[i + 2] = t;
                    i += 3;
                    self.triple = None;
                } else {
                    i += 1;
                }
                continue;
            }
            if quote != 0 {
                if c == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if c == quote {
                    out[i] = c;
                    if let Some(s) = lit_start.take() {
                        literals.push(Literal {
                            start: s,
                            end: i + 1,
                            content: input[s + 1..i].to_string(),
                        });
                    }
                    quote = 0;
                }
                i += 1;
                continue;
            }
            if c == b'\'' || c == b'"' {
                if i + 2 < n && b[i + 1] == c && b[i + 2] == c {
                    out[i] = c;
                    out[i + 1] = c;
                    out[i + 2] = c;
                    i += 3;
                    self.triple = Some(c);
                } else {
                    out[i] = c;
                    quote = c;
                    lit_start = Some(i);
                    i += 1;
                }
                continue;
            }
            if c == b'#' {
                break;
            }
            out[i] = c;
            i += 1;
        }
        Masked {
            text: String::from_utf8(out).expect("masked text stays UTF-8"),
            literals,
        }
    }
}

fn indent_of(line: &str) -> usize {
    line.bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count()
}

/// Last body line of the indented block opened at `header`.
fn block_end(masked: &[String], header: usize, indent: usize) -> usize {
    let mut end = header;
    for (i, line) in masked.iter().enumerate().skip(header + 1) {
        if line.trim().is_empty() {
            continue;
        }
        if indent_of(line) > indent {
            end = i;
        } else {
            break;
        }
    }
    end
}

/// First decorator line at the header's own indent, else the header itself.
fn decorator_start(masked: &[String], header: usize) -> usize {
    let indent = indent_of(&masked[header]);
    let mut start = header;
    while start > 0 {
        if masked[start - 1].trim_start().starts_with('@')
            && indent_of(&masked[start - 1]) == indent
        {
            start -= 1;
        } else {
            break;
        }
    }
    start
}

/// Last line of the `def` signature: the first line at/after `header` where
/// brackets balance.
fn signature_end(masked: &[String], header: usize) -> usize {
    let mut depth = 0i32;
    for (i, line) in masked.iter().enumerate().skip(header) {
        for c in line.bytes() {
            match c {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
        }
        if depth <= 0 {
            return i;
        }
    }
    masked.len() - 1
}

/// Last line of the logical line opened at `start` (bracket depth or a
/// trailing backslash continues it).
fn continuation_end(masked: &[String], start: usize) -> usize {
    let mut depth = 0i32;
    let mut end = start;
    for (i, line) in masked.iter().enumerate().skip(start) {
        for c in line.bytes() {
            match c {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
        }
        end = i;
        if depth <= 0 && !line.trim_end().ends_with('\\') {
            break;
        }
    }
    end
}

/// Byte ranges of the top-level `sep`-separated pieces of `text`.
fn split_ranges(text: &str, sep: u8) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let mut ranges = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            c if c == sep && depth == 0 => {
                ranges.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    ranges.push((start, b.len()));
    ranges
}

fn is_exc_annotation(ann: &str) -> bool {
    let compact: String = ann.chars().filter(|c| !c.is_whitespace()).collect();
    let s = compact.trim_matches(|c| c == '\'' || c == '"');
    if s.contains("ClassifiedError") {
        return false;
    }
    let s = s
        .strip_prefix("typing.Optional[")
        .or_else(|| s.strip_prefix("Optional["))
        .unwrap_or(s);
    EXC_TYPE_RE.is_match(s)
}

/// Exception parameter names of one `def` signature. `raw_sig` and
/// `masked_sig` cover the same lines and have equal length.
fn exc_params(raw_sig: &str, masked_sig: &str) -> Vec<String> {
    let b = masked_sig.as_bytes();
    let open = match b.iter().position(|&c| c == b'(') {
        Some(o) => o,
        None => return Vec::new(),
    };
    let mut depth = 0i32;
    let mut close = b.len();
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    close = i;
                    break;
                }
            }
            _ => {}
        }
    }
    let mut excs = Vec::new();
    for (s, e) in split_ranges(&masked_sig[open + 1..close], b',') {
        let mpart = &masked_sig[open + 1 + s..open + 1 + e];
        let rpart = &raw_sig[open + 1 + s..open + 1 + e];
        let whole = rpart.trim();
        if whole.is_empty() || whole == "*" || whole == "/" {
            continue;
        }
        let mb = mpart.as_bytes();
        let mut md = 0i32;
        let mut eq = None;
        let mut colon = None;
        for (i, &c) in mb.iter().enumerate() {
            match c {
                b'(' | b'[' | b'{' => md += 1,
                b')' | b']' | b'}' => md -= 1,
                b'=' if md == 0 && eq.is_none() => eq = Some(i),
                b':' if md == 0 && colon.is_none() => colon = Some(i),
                _ => {}
            }
        }
        let (name_raw, ann) = match (colon, eq) {
            (Some(c), Some(q)) if c < q => (&rpart[..c], Some(rpart[c + 1..q].to_string())),
            (Some(c), None) => (&rpart[..c], Some(rpart[c + 1..].to_string())),
            (_, Some(q)) => (&rpart[..q], None),
            (None, None) => (rpart, None),
        };
        let name = name_raw.trim();
        if name.starts_with('*') || !IDENT_RE.is_match(name) {
            continue;
        }
        let is_exc = match ann {
            Some(a) => is_exc_annotation(&a),
            None => EXC_NAME_RE.is_match(name),
        };
        if is_exc {
            excs.push(name.to_string());
        }
    }
    excs
}

/// Exception parameter names of a lambda: text after the `lambda` keyword up
/// to the first depth-0 `:` (masked, so no annotations are possible).
fn lambda_exc_params(after: &str) -> Vec<String> {
    let b = after.as_bytes();
    let mut depth = 0i32;
    let mut ci = None;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b':' if depth == 0 => {
                ci = Some(i);
                break;
            }
            _ => {}
        }
    }
    let ci = match ci {
        Some(c) => c,
        None => return Vec::new(),
    };
    let mut excs = Vec::new();
    for (s, e) in split_ranges(&after[..ci], b',') {
        let mut p = after[s..e].trim().to_string();
        if p.is_empty() || p == "*" || p == "/" || p.starts_with('*') {
            continue;
        }
        if let Some(ei) = p.find('=') {
            p.truncate(ei);
            p = p.trim().to_string();
        }
        if IDENT_RE.is_match(&p) && EXC_NAME_RE.is_match(&p) {
            excs.push(p);
        }
    }
    excs
}

/// Whether `expr` (masked) is text derived from an exception parameter:
/// `str(exc)` / `repr(exc)` with an optional case/strip chain, or a harvested
/// text local (likewise chained).
fn is_text_expr(expr: &str, excs: &[String], locals: &BTreeSet<String>) -> bool {
    let mut core = expr.trim();
    loop {
        let t = core.trim_end();
        match CHAIN_RE.find(t) {
            Some(m) => core = t[..m.start()].trim_end(),
            None => {
                core = t;
                break;
            }
        }
    }
    if let Some(cap) = STR_REPR_RE.captures(core) {
        let inner = cap[1].trim();
        return excs.iter().any(|e| e == inner);
    }
    locals.contains(core)
}

fn closes_exceed_opens(s: &str) -> bool {
    let mut depth = 0i32;
    for c in s.bytes() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    depth < 0
}

/// Best-effort normalization of an assignment value for the text test: drop a
/// trailing statement colon, unbalanced closers, and balanced outer parens.
fn normalize_expr(s: &str) -> &str {
    let mut t = s.trim();
    loop {
        let u = t.trim_end();
        if let Some(stripped) = u.strip_suffix(':') {
            t = stripped.trim_end();
            continue;
        }
        if matches!(u.as_bytes().last(), Some(b')' | b']' | b'}')) && closes_exceed_opens(u) {
            t = u[..u.len() - 1].trim_end();
            continue;
        }
        break;
    }
    loop {
        let u = t.trim();
        if u.starts_with('(') && u.ends_with(')') && u.len() >= 2 {
            t = u[1..u.len() - 1].trim();
        } else {
            break;
        }
    }
    t
}

/// Split a masked `;`-free statement into assignment targets and value.
/// Returns `None` when there is no depth-0 `=` (or no valid target).
fn split_assign(part: &str) -> Option<(Vec<String>, String)> {
    let b = part.as_bytes();
    let mut depth = 0i32;
    let mut cuts = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { 0 };
                let next = if i + 1 < b.len() { b[i + 1] } else { 0 };
                if prev == b'=' || prev == b'!' || prev == b'<' || prev == b'>' || prev == b':' {
                    // `==`, `!=`, `<=`, `>=`, `:=`: not an assignment.
                } else if next == b'=' || next == b'>' {
                    // `==`, `=>`: not an assignment.
                } else {
                    cuts.push(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    if cuts.is_empty() {
        return None;
    }
    let mut pieces = Vec::new();
    let mut s = 0;
    for c in &cuts {
        pieces.push(part[s..*c].trim());
        s = c + 1;
    }
    pieces.push(part[s..].trim());
    let value = pieces.pop().unwrap_or("").to_string();
    let mut targets = Vec::new();
    for t in pieces {
        let name = match t.find(':') {
            Some(ci) => t[..ci].trim(),
            None => t,
        };
        if IDENT_RE.is_match(name) {
            targets.push(name.to_string());
        }
    }
    if targets.is_empty() {
        return None;
    }
    Some((targets, value))
}

/// The four-round text-local fold from upstream: locals assigned from text
/// stay text, so `low = msg.casefold()` chains resolve.
fn harvest_text_locals(
    parts: &[(usize, String, Vec<Literal>)],
    excs: &[String],
) -> BTreeSet<String> {
    let mut locals = BTreeSet::new();
    for _ in 0..4 {
        for (_, text, _) in parts {
            for cap in WALRUS_RE.captures_iter(text) {
                if is_text_expr(normalize_expr(&cap[2]), excs, &locals) {
                    locals.insert(cap[1].to_string());
                }
            }
            if let Some((targets, value)) = split_assign(text) {
                if is_text_expr(normalize_expr(&value), excs, &locals) {
                    for t in targets {
                        locals.insert(t);
                    }
                }
            }
        }
    }
    locals
}

fn literal_at<'a>(literals: &'a [Literal], pos: usize) -> Option<&'a str> {
    literals
        .iter()
        .find(|l| l.start == pos)
        .map(|l| l.content.as_str())
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    i
}

fn read_ident(text: &str, i: usize) -> Option<(String, usize)> {
    let b = text.as_bytes();
    let mut j = i;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
        j += 1;
    }
    if j == i {
        return None;
    }
    Some((text[i..j].to_string(), j))
}

/// Parse `getattr(EXC, 'response' [, ...])` at `g`; return the index past the
/// closing `)` on success.
fn parse_response_getattr(
    part: &str,
    literals: &[Literal],
    excs: &[String],
    g: usize,
) -> Option<usize> {
    let b = part.as_bytes();
    let mut i = skip_ws(b, g + 7);
    if b.get(i) != Some(&b'(') {
        return None;
    }
    i = skip_ws(b, i + 1);
    let (ident, j) = read_ident(part, i)?;
    if !excs.iter().any(|e| e == &ident) {
        return None;
    }
    i = skip_ws(b, j);
    if b.get(i) != Some(&b',') {
        return None;
    }
    i = skip_ws(b, i + 1);
    match b.get(i) {
        Some(b'\'') | Some(b'"') => {}
        _ => return None,
    }
    if literal_at(literals, i) != Some("response") {
        return None;
    }
    let lend = literals.iter().find(|l| l.start == i)?.end;
    let mut k = lend;
    while k < b.len() && b[k] != b')' {
        if b[k] == b'(' {
            return None;
        }
        k += 1;
    }
    if k >= b.len() {
        return None;
    }
    Some(k + 1)
}

/// Whether one `getattr` call at `g` reads an exception's status code.
fn parse_getattr(part: &str, literals: &[Literal], excs: &[String], g: usize) -> bool {
    let b = part.as_bytes();
    let mut i = skip_ws(b, g + 7);
    if b.get(i) != Some(&b'(') {
        return false;
    }
    i = skip_ws(b, i + 1);
    if part[i..].starts_with("getattr") {
        let after = match parse_response_getattr(part, literals, excs, i) {
            Some(a) => a,
            None => return false,
        };
        let mut j = skip_ws(b, after);
        if b.get(j) != Some(&b',') {
            return false;
        }
        j = skip_ws(b, j + 1);
        if !matches!(b.get(j), Some(b'\'') | Some(b'"')) {
            return false;
        }
        return literal_at(literals, j) == Some("status_code");
    }
    let (ident, mut j) = match read_ident(part, i) {
        Some(v) => v,
        None => return false,
    };
    if !excs.iter().any(|e| e == &ident) {
        return false;
    }
    j = skip_ws(b, j);
    if b.get(j) == Some(&b'.') {
        j = skip_ws(b, j + 1);
        if !part[j..].starts_with("response") {
            return false;
        }
        j += 8;
        if let Some(&c) = b.get(j) {
            if c.is_ascii_alphanumeric() || c == b'_' {
                return false;
            }
        }
        j = skip_ws(b, j);
    }
    if b.get(j) != Some(&b',') {
        return false;
    }
    j = skip_ws(b, j + 1);
    if !matches!(b.get(j), Some(b'\'') | Some(b'"')) {
        return false;
    }
    match literal_at(literals, j) {
        Some("status_code") => true,
        Some("response") => {
            let lend = match literals.iter().find(|l| l.start == j) {
                Some(l) => l.end,
                None => return false,
            };
            let mut k = lend;
            while k < b.len() && b[k] != b')' {
                if b[k] == b'(' {
                    return false;
                }
                k += 1;
            }
            if k >= b.len() {
                return false;
            }
            let mut k = skip_ws(b, k + 1);
            if b.get(k) != Some(&b'.') {
                return false;
            }
            k = skip_ws(b, k + 1);
            if !part[k..].starts_with("status_code") {
                return false;
            }
            k += 11;
            match b.get(k) {
                None => true,
                Some(&c) => {
                    !(c.is_ascii_alphanumeric()
                        || c == b'_'
                        || c == b'.'
                        || c == b'('
                        || c == b'[')
                }
            }
        }
        _ => false,
    }
}

fn getattr_status(part: &str, literals: &[Literal], excs: &[String]) -> bool {
    for m in GETATTR_RE.find_iter(part) {
        let matched = m.as_str();
        let g = m.start() + matched.find("getattr").expect("getattr literal");
        if parse_getattr(part, literals, excs, g) {
            return true;
        }
    }
    false
}

/// Whether `prefix` (text before an `in`) shows the `in` is loop syntax
/// (`for x in ...`, including comprehensions), not a `Compare` node.
fn is_loop_in(prefix: &str) -> bool {
    let mut chunk = prefix;
    for sep in [':', ';', '(', '[', '{'] {
        if let Some(pos) = chunk.rfind(sep) {
            chunk = &chunk[pos + 1..];
        }
    }
    LOOP_FOR_RE.is_match(chunk)
}

/// The comparator of an `in` test: text after `op_end` up to a top-level
/// terminator (`,`, `:`, a closing bracket, or `and` / `or` / `if` / `else` /
/// `for`).
fn comparator(part: &str, from: usize) -> &str {
    let b = part.as_bytes();
    let mut depth = 0i32;
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return part[from..i].trim();
                }
            }
            b',' | b';' | b':' if depth == 0 => return part[from..i].trim(),
            _ => {}
        }
        if depth == 0 && (i == from || (!b[i - 1].is_ascii_alphanumeric() && b[i - 1] != b'_')) {
            for kw in ["and", "or", "if", "else", "for"] {
                if part[i..].starts_with(kw) {
                    let after = i + kw.len();
                    let boundary = match part.as_bytes().get(after) {
                        None => true,
                        Some(c) => !c.is_ascii_alphanumeric() && *c != b'_',
                    };
                    if boundary {
                        return part[from..i].trim();
                    }
                }
            }
        }
        i += 1;
    }
    part[from..].trim()
}

fn in_test_flags(part: &str, excs: &[String], locals: &BTreeSet<String>) -> bool {
    for m in IN_RE.find_iter(part) {
        if is_loop_in(&part[..m.start()]) {
            continue;
        }
        let comp = comparator(part, m.end());
        if is_text_expr(normalize_expr(comp), excs, locals) {
            return true;
        }
    }
    false
}

/// A depth-0 delimiter that ends a probe-call receiver going backward.
fn is_receiver_delim(c: u8) -> bool {
    b",=:;+-*/%<>!&|^~@".contains(&c)
}

/// The receiver of a method call whose `.` sits at `dot`: scan back over a
/// balanced chain, stopping at a depth-0 delimiter.
fn receiver_before(part: &str, dot: usize) -> &str {
    let b = part.as_bytes();
    let mut depth = 0i32;
    let mut i = dot;
    while i > 0 {
        i -= 1;
        match b[i] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' => {
                if depth == 0 {
                    return part[i + 1..dot].trim();
                }
                depth -= 1;
            }
            b' ' | b'\t' if depth == 0 => {
                let suffix = part[i + 1..dot].trim_start();
                if suffix.starts_with('(') || suffix.starts_with('.') {
                    continue;
                }
                return part[i + 1..dot].trim();
            }
            _ => {
                if depth == 0 && is_receiver_delim(b[i]) {
                    return part[i + 1..dot].trim();
                }
            }
        }
    }
    part[..dot].trim()
}

/// Arguments of the call opened at `open` (index of `(`), split on top-level
/// commas; the rest of the string when unbalanced.
fn call_args(part: &str, open: usize) -> Vec<String> {
    let b = part.as_bytes();
    let mut args = Vec::new();
    let mut depth = 0i32;
    let mut start = open + 1;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    args.push(part[start..i].trim().to_string());
                    return args;
                }
            }
            b',' if depth == 1 => {
                args.push(part[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    args.push(part[start..].trim().to_string());
    args
}

fn probe_flags(part: &str, excs: &[String], locals: &BTreeSet<String>) -> bool {
    for m in METHOD_PROBE_RE.find_iter(part) {
        // `m` starts at the `.`; the receiver ends where the match starts.
        let dot = part[..m.end()]
            .rfind('.')
            .expect("method probe starts with a dot");
        if is_text_expr(receiver_before(part, dot), excs, locals) {
            return true;
        }
        for arg in call_args(part, m.end() - 1) {
            if is_text_expr(normalize_expr(&arg), excs, locals) {
                return true;
            }
        }
    }
    for m in BARE_PROBE_RE.find_iter(part) {
        for arg in call_args(part, m.end() - 1) {
            if is_text_expr(normalize_expr(&arg), excs, locals) {
                return true;
            }
        }
    }
    false
}

fn status_direct_re(excs: &[String]) -> Regex {
    let alt: Vec<String> = excs.iter().map(|e| regex::escape(e)).collect();
    let alt = alt.join("|");
    Regex::new(&format!(
        r"(?:^|[^0-9A-Za-z_.])(?:{alt})(?:\s*\.\s*response)?\s*\.\s*status_code(?:[^0-9A-Za-z_.(\[]|$)"
    ))
    .expect("status pattern")
}

struct Span {
    start: usize,
    end: usize,
}

struct Scope {
    start: usize,
    end: usize,
    excs: Vec<String>,
}

struct Seg {
    start: usize,
    text: String,
    literals: Vec<Literal>,
}

/// Split a masked logical line on top-level `;`, rebasing literal offsets.
fn split_semis(seg: &Seg) -> Vec<(usize, String, Vec<Literal>)> {
    let b = seg.text.as_bytes();
    let mut depth = 0i32;
    let mut start = 0;
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b';' if depth == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push((start, b.len()));
    let mut parts = Vec::new();
    for (s, e) in out {
        let text = seg.text[s..e].trim().to_string();
        if text.is_empty() {
            continue;
        }
        let mut lits = Vec::new();
        for l in &seg.literals {
            if l.start >= s && l.end <= e {
                lits.push(Literal {
                    start: l.start - s,
                    end: l.end - s,
                    content: l.content.clone(),
                });
            }
        }
        parts.push((seg.start, text, lits));
    }
    parts
}

/// Flagged 1-based line numbers of private API-error predicates in `source`.
pub fn find_private_error_predicates(source: &str) -> Vec<usize> {
    let raw: Vec<&str> = source.lines().collect();
    if raw.is_empty() {
        return Vec::new();
    }
    let mut masker = Masker::default();
    let masked: Vec<String> = raw.iter().map(|l| masker.mask(l).text).collect();

    // Candidate scopes plus every nested span (def / class / lambda bodies
    // are outside the enclosing scope's own nodes, like upstream `_own`).
    let mut inner_spans: Vec<Span> = Vec::new();
    let mut scopes: Vec<Scope> = Vec::new();
    for (i, line) in masked.iter().enumerate() {
        if DEF_RE.is_match(line) {
            let start = decorator_start(&masked, i);
            let end = block_end(&masked, i, indent_of(line));
            let sig_end = signature_end(&masked, i).min(masked.len() - 1);
            let raw_sig = raw[i..=sig_end].join("\n");
            let masked_sig = masked[i..=sig_end].join("\n");
            inner_spans.push(Span { start, end });
            scopes.push(Scope { start, end, excs: exc_params(&raw_sig, &masked_sig) });
        } else if CLASS_RE.is_match(line) {
            let start = decorator_start(&masked, i);
            inner_spans.push(Span { start, end: block_end(&masked, i, indent_of(line)) });
        }
    }
    for (i, line) in masked.iter().enumerate() {
        for m in LAMBDA_RE.find_iter(line) {
            let after = &line[m.end() - 1..];
            let excs = lambda_exc_params(after);
            let end = continuation_end(&masked, i);
            inner_spans.push(Span { start: i, end });
            scopes.push(Scope { start: i, end, excs });
        }
    }

    // Logical lines: join bracket/backslash continuations, then re-mask.
    let mut segs_raw: Vec<(usize, String)> = Vec::new();
    let mut cur = String::new();
    let mut cur_start = 0;
    let mut depth = 0i32;
    for (i, m) in masked.iter().enumerate() {
        if cur.is_empty() {
            cur_start = i;
        } else {
            cur.push(' ');
        }
        cur.push_str(raw[i]);
        for c in m.bytes() {
            match c {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
        }
        if depth <= 0 && !m.trim_end().ends_with('\\') {
            segs_raw.push((cur_start, std::mem::take(&mut cur)));
            depth = 0;
        }
    }
    if !cur.is_empty() {
        segs_raw.push((cur_start, cur));
    }
    let mut seg_masker = Masker::default();
    let segs: Vec<Seg> = segs_raw
        .into_iter()
        .map(|(start, r)| {
            let m = seg_masker.mask(&r);
            Seg { start, text: m.text, literals: m.literals }
        })
        .collect();

    let mut findings = BTreeSet::new();
    for scope in &scopes {
        if scope.excs.is_empty() {
            continue;
        }
        let nested: Vec<&Span> = inner_spans
            .iter()
            .filter(|s| s.start > scope.start && s.end <= scope.end)
            .collect();
        let mut parts: Vec<(usize, String, Vec<Literal>)> = Vec::new();
        for seg in &segs {
            if seg.start < scope.start || seg.start > scope.end {
                continue;
            }
            if nested
                .iter()
                .any(|s| seg.start >= s.start && seg.start <= s.end)
            {
                continue;
            }
            parts.extend(split_semis(seg));
        }
        if parts.is_empty() {
            continue;
        }
        let locals = harvest_text_locals(&parts, &scope.excs);
        let status_re = status_direct_re(&scope.excs);
        for (lineno, text, lits) in &parts {
            let flagged = status_re.is_match(text)
                || getattr_status(text, lits, &scope.excs)
                || in_test_flags(text, &scope.excs, &locals)
                || probe_flags(text, &scope.excs, &locals);
            if flagged {
                findings.insert(*lineno + 1);
            }
        }
    }
    findings.into_iter().collect()
}
