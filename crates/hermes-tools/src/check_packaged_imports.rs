//! Fail when packaged code imports a regular package the wheel would not ship.
//!
//! PARITY: `scripts/check_packaged_imports.py` @ a6d60ed (whole module, 139 LOC).
//! Leaf `check_packaged_imports`; no collision in `src/` (checked 2026-12-08).
//! Observable behavior: [`unshipped_imports`] returns the sorted missing
//! package names; [`report_for`] renders the exact exit code and message text.
//!
//! DOCUMENTED DIVERGENCES:
//! - No `ast` crate: imports and `try`/`except`/`if TYPE_CHECKING` guards are
//!   found by a line-oriented scan (comments and string contents stripped,
//!   backslash and bracket continuations joined). Plain `import`/`from`
//!   statements — the only shape the check consumes — parse exactly; exotic
//!   one-liners fall back to best-effort splitting.
//! - `tomllib` is std-only here: only the
//!   `[tool.setuptools.packages.find]` `include` string array is read.
//! - `git ls-files` runs without the 60 s timeout (std has no timed wait).
//! - `str.isidentifier` is approximated (first char alphabetic/`_`, rest
//!   alphanumeric/`_`): package directories the wheel could ship are ASCII.
//! - `fnmatch` supports `*`, `?`, `[...]`/`[!...]` with `-` ranges;
//!   backslashes match literally.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::Path;

/// Handler names that make a `try` body optional (upstream `_IMPORT_ERRORS`).
const IMPORT_ERRORS: [&str; 2] = ["ImportError", "ModuleNotFoundError"];

/// Case-sensitive glob match (upstream `fnmatch.fnmatchcase` on dotted names).
pub fn fnmatchcase(name: &str, pattern: &str) -> bool {
    match_glob(
        &name.chars().collect::<Vec<char>>(),
        &pattern.chars().collect::<Vec<char>>(),
    )
}

fn match_glob(name: &[char], pat: &[char]) -> bool {
    if pat.is_empty() {
        return name.is_empty();
    }
    match pat[0] {
        '*' => {
            let mut q = 1;
            while q < pat.len() && pat[q] == '*' {
                q += 1;
            }
            (0..=name.len()).any(|i| match_glob(&name[i..], &pat[q..]))
        }
        '?' => !name.is_empty() && match_glob(&name[1..], &pat[1..]),
        '[' => {
            if name.is_empty() {
                return false;
            }
            match parse_class(name[0], pat) {
                ClassParse::Literal => name[0] == '[' && match_glob(&name[1..], &pat[1..]),
                ClassParse::Match(consumed) => match_glob(&name[1..], &pat[consumed..]),
                ClassParse::NoMatch => false,
            }
        }
        c => !name.is_empty() && name[0] == c && match_glob(&name[1..], &pat[1..]),
    }
}

enum ClassParse {
    Literal,
    Match(usize),
    NoMatch,
}

fn parse_class(c: char, pat: &[char]) -> ClassParse {
    let mut j = 1;
    let mut negate = false;
    if j < pat.len() && pat[j] == '!' {
        negate = true;
        j += 1;
    }
    if j < pat.len() && pat[j] == ']' {
        j += 1;
    }
    while j < pat.len() && pat[j] != ']' {
        j += 1;
    }
    if j >= pat.len() {
        return ClassParse::Literal;
    }
    let mut k = 1 + usize::from(negate);
    let mut hit = false;
    if k < j && pat[k] == ']' {
        if c == ']' {
            hit = true;
        }
        k += 1;
    }
    let mut prev: Option<char> = None;
    while k < j {
        if pat[k] == '\\' && k + 1 < j {
            if pat[k + 1] == c {
                hit = true;
            }
            prev = Some(pat[k + 1]);
            k += 2;
        } else if pat[k] == '-' && prev.is_some() && k + 1 < j {
            let lo = prev.unwrap_or('-');
            let hi = pat[k + 1];
            if lo <= c && c <= hi {
                hit = true;
            }
            prev = None;
            k += 2;
        } else {
            if pat[k] == c {
                hit = true;
            }
            prev = Some(pat[k]);
            k += 1;
        }
    }
    if hit != negate {
        ClassParse::Match(j + 1)
    } else {
        ClassParse::NoMatch
    }
}

/// Read the `include` string array under
/// `[tool.setuptools.packages.find]` (upstream `shipped_packages` TOML load).
pub fn parse_include_patterns(pyproject_text: &str) -> Vec<String> {
    let text = pyproject_text.strip_prefix('\u{FEFF}').unwrap_or(pyproject_text);
    let mut in_target = false;
    let mut buf: Option<String> = None;
    for raw in text.lines() {
        let line = strip_toml_comment(raw);
        let line = line.trim();
        if line.starts_with('[') {
            if buf.is_some() {
                break;
            }
            if let Some(end) = line.find(']') {
                in_target = line[1..end].trim() == "tool.setuptools.packages.find";
            } else {
                in_target = false;
            }
            continue;
        }
        if !in_target {
            continue;
        }
        if let Some(current) = buf.as_mut() {
            current.push('\n');
            current.push_str(line);
            if has_closing_bracket(current) {
                break;
            }
            continue;
        }
        let Some(eq) = line.find('=') else {
            continue;
        };
        if line[..eq].trim() != "include" {
            continue;
        }
        let value = line[eq + 1..].trim();
        if value.starts_with('[') {
            if has_closing_bracket(value) {
                return parse_toml_string_array(value);
            }
            buf = Some(value.to_string());
        } else if let Some(single) = parse_toml_string(value) {
            return vec![single];
        } else {
            return Vec::new();
        }
    }
    buf.map(|b| parse_toml_string_array(&b)).unwrap_or_default()
}

fn strip_toml_comment(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    let mut in_single = false;
    let mut in_double = false;
    while let Some(c) = chars.next() {
        if in_single {
            out.push(c);
            if c == '\'' {
                in_single = false;
            }
        } else if in_double {
            out.push(c);
            if c == '\\' {
                if let Some(e) = chars.next() {
                    out.push(e);
                }
            } else if c == '"' {
                in_double = false;
            }
        } else if c == '\'' {
            in_single = true;
            out.push(c);
        } else if c == '"' {
            in_double = true;
            out.push(c);
        } else if c == '#' {
            break;
        } else {
            out.push(c);
        }
    }
    out
}

fn has_closing_bracket(text: &str) -> bool {
    let mut in_single = false;
    let mut in_double = false;
    let mut esc = false;
    for c in text.chars() {
        if in_single {
            if c == '\'' {
                in_single = false;
            }
        } else if in_double {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_double = false;
            }
        } else if c == '\'' {
            in_single = true;
        } else if c == '"' {
            in_double = true;
        } else if c == ']' {
            return true;
        }
    }
    false
}

fn parse_toml_string_array(text: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut raw = String::new();
            let mut esc = false;
            let mut closed = false;
            for c2 in chars.by_ref() {
                if esc {
                    raw.push('\\');
                    raw.push(c2);
                    esc = false;
                } else if c2 == '\\' {
                    esc = true;
                } else if c2 == '"' {
                    closed = true;
                    break;
                } else {
                    raw.push(c2);
                }
            }
            if esc {
                raw.push('\\');
            }
            if closed {
                values.push(unescape_basic(&raw));
            }
        } else if c == '\'' {
            let mut s = String::new();
            let mut closed = false;
            for c2 in chars.by_ref() {
                if c2 == '\'' {
                    closed = true;
                    break;
                }
                s.push(c2);
            }
            if closed {
                values.push(s);
            }
        }
    }
    values
}

fn parse_toml_string(value: &str) -> Option<String> {
    let v = value.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        return Some(unescape_basic(&v[1..v.len() - 1]));
    }
    if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        return Some(v[1..v.len() - 1].to_string());
    }
    None
}

fn unescape_basic(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(e) => {
                    out.push('\\');
                    out.push(e);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Parent directory parts of a POSIX repo path (`PurePosixPath.parent.parts`).
pub fn parent_package(rel: &str) -> Vec<String> {
    let trimmed = rel.strip_prefix("./").unwrap_or(rel);
    let mut parts: Vec<&str> = trimmed.split('/').collect();
    if parts.is_empty() {
        return Vec::new();
    }
    parts.pop();
    parts
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c == '_' || c.is_alphabetic() => (),
        _ => return false,
    }
    chars.all(|c| c == '_' || c.is_alphanumeric())
}

/// Dotted names the wheel ships (upstream `shipped_packages` minus TOML I/O).
pub fn shipped_packages(include: &[String], tracked: &[String]) -> BTreeSet<String> {
    let mut dirs: BTreeSet<Vec<String>> = BTreeSet::new();
    for rel in tracked {
        let parent = parent_package(rel);
        if !parent.is_empty() {
            dirs.insert(parent);
        }
    }
    let mut packages = BTreeSet::new();
    for parts in &dirs {
        for i in 1..=parts.len() {
            packages.insert(parts[..i].join("."));
        }
    }
    packages
        .into_iter()
        .filter(|p| include.iter().any(|pat| fnmatchcase(p, pat)))
        .collect()
}

fn shipped_file_rels<'a>(
    tracked: &'a [String],
    shipped: &BTreeSet<String>,
) -> Vec<&'a String> {
    tracked
        .iter()
        .filter(|rel| {
            let r: &str = rel;
            if !r.contains('/') {
                r != "setup.py"
            } else {
                shipped.contains(&parent_package(r).join("."))
            }
        })
        .collect()
}

#[derive(Debug)]
struct LogLine {
    indent: usize,
    text: String,
}

fn indent_width(prefix: &str) -> usize {
    let mut w = 0;
    for c in prefix.chars() {
        if c == ' ' {
            w += 1;
        } else if c == '\t' {
            w += 8 - (w % 8);
        } else {
            break;
        }
    }
    w
}

/// Join physical lines into logical lines: strip comments and string
/// contents, join backslash and bracket continuations with a space.
fn logical_lines(source: &str) -> Vec<LogLine> {
    let src = source.strip_prefix('\u{FEFF}').unwrap_or(source);
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut buf_indent = 0;
    let mut depth: usize = 0;
    let mut in_tri_single = false;
    let mut in_tri_double = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut esc = false;
    for raw in src.lines() {
        let indent = indent_width(raw);
        let chars: Vec<char> = raw.chars().collect();
        let mut code = String::new();
        let mut i = 0;
        while i < chars.len() {
            if in_tri_single {
                if chars[i..].starts_with(&['\'', '\'', '\'']) {
                    in_tri_single = false;
                    i += 3;
                } else {
                    i += 1;
                }
                continue;
            }
            if in_tri_double {
                if chars[i..].starts_with(&['"', '"', '"']) {
                    in_tri_double = false;
                    i += 3;
                } else {
                    i += 1;
                }
                continue;
            }
            if in_single {
                if esc {
                    esc = false;
                } else if chars[i] == '\\' {
                    esc = true;
                } else if chars[i] == '\'' {
                    in_single = false;
                }
                i += 1;
                continue;
            }
            if in_double {
                if esc {
                    esc = false;
                } else if chars[i] == '\\' {
                    esc = true;
                } else if chars[i] == '"' {
                    in_double = false;
                }
                i += 1;
                continue;
            }
            let c = chars[i];
            if c == '#' {
                break;
            }
            if c == '\'' || c == '"' {
                if c == '\'' && chars[i..].starts_with(&['\'', '\'', '\'']) {
                    in_tri_single = true;
                    i += 3;
                } else if c == '"' && chars[i..].starts_with(&['"', '"', '"']) {
                    in_tri_double = true;
                    i += 3;
                } else if c == '\'' {
                    in_single = true;
                    i += 1;
                } else {
                    in_double = true;
                    i += 1;
                }
                continue;
            }
            if c == '(' || c == '[' || c == '{' {
                depth += 1;
                code.push(c);
            } else if c == ')' || c == ']' || c == '}' {
                depth = depth.saturating_sub(1);
                code.push(c);
            } else {
                code.push(c);
            }
            i += 1;
        }
        if in_tri_single || in_tri_double {
            continue;
        }
        if in_single || in_double {
            if esc {
                esc = false;
                continue;
            }
            in_single = false;
            in_double = false;
        }
        let trimmed = code.trim();
        if depth > 0 || trimmed.ends_with('\\') {
            if buf.is_empty() {
                buf_indent = indent;
            }
            let mut piece = trimmed.to_string();
            if piece.ends_with('\\') {
                piece.pop();
            }
            buf.push_str(piece.trim());
            buf.push(' ');
            continue;
        }
        let from_buf = !buf.is_empty();
        let text = if from_buf {
            let combined = format!("{buf}{trimmed}");
            buf.clear();
            combined
        } else {
            trimmed.to_string()
        };
        if text.trim().is_empty() {
            continue;
        }
        out.push(LogLine {
            indent: if from_buf { buf_indent } else { indent },
            text,
        });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Try,
    Handler,
    TryClause,
    IfBody,
    IfElse,
    Func,
}

#[derive(Debug, Clone)]
struct Block {
    kind: Kind,
    header_indent: usize,
    owner_try: Option<usize>,
    exc: String,
    is_tc: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineClause {
    Except,
    Else,
    Finally,
    Elif,
    Other,
}

fn split_header(text: &str) -> Option<(String, String)> {
    let mut depth: usize = 0;
    for (idx, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => {
                return Some((
                    text[..idx].trim().to_string(),
                    text[idx + 1..].trim().to_string(),
                ));
            }
            _ => {}
        }
    }
    None
}

fn keyword_rest<'a>(text: &'a str, kw: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(kw)?;
    if rest.is_empty() {
        return Some(rest);
    }
    let c = rest.chars().next()?;
    if c.is_whitespace() || c == '(' || c == '*' || c == ';' || c == ':' {
        Some(rest)
    } else {
        None
    }
}

fn is_bare_keyword(head: &str, kw: &str) -> bool {
    keyword_rest(head, kw).is_some_and(|r| r.trim().is_empty())
}

fn is_def(head: &str) -> bool {
    if keyword_rest(head, "def").is_some() {
        return true;
    }
    if let Some(rest) = keyword_rest(head, "async") {
        return keyword_rest(rest.trim_start(), "def").is_some();
    }
    false
}

fn clause_of(text: &str) -> LineClause {
    let head = match split_header(text) {
        Some((head, _)) => head,
        None => return LineClause::Other,
    };
    if keyword_rest(&head, "except").is_some() {
        return LineClause::Except;
    }
    if head == "else" {
        return LineClause::Else;
    }
    if head == "finally" {
        return LineClause::Finally;
    }
    if keyword_rest(&head, "elif").is_some() {
        return LineClause::Elif;
    }
    LineClause::Other
}

fn top_is(stack: &[usize], blocks: &[Block], kind: Kind) -> bool {
    stack
        .last()
        .is_some_and(|top| blocks[*top].kind == kind)
}

fn is_type_checking(test: &str) -> bool {
    let mut t = test.trim();
    loop {
        if t.len() >= 2 && t.starts_with('(') && t.ends_with(')') {
            t = t[1..t.len() - 1].trim();
        } else {
            break;
        }
    }
    t == "TYPE_CHECKING" || t.ends_with(".TYPE_CHECKING")
}

fn parse_import_list(rest: &str) -> Vec<String> {
    let mut names = Vec::new();
    for part in rest.split(',') {
        let toks: Vec<&str> = part.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        let name = if toks.len() >= 3 && toks[toks.len() - 2] == "as" {
            toks[..toks.len() - 2].join(" ")
        } else {
            toks[0].to_string()
        };
        let name = name.trim().to_string();
        if !name.is_empty() {
            names.push(name);
        }
    }
    names
}

fn find_import_keyword(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + 6 <= bytes.len() {
        if &bytes[i..i + 6] == b"import" {
            let before = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let after = i + 6 == bytes.len()
                || !(bytes[i + 6].is_ascii_alphanumeric() || bytes[i + 6] == b'_');
            if before && after {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn relative_base(package: &[String], level: usize) -> Vec<String> {
    let len = package.len() as isize;
    let at = len - level as isize + 1;
    let take = if at < 0 {
        (len + at).max(0)
    } else {
        at.min(len)
    } as usize;
    package[..take].to_vec()
}

fn parse_from_statement(simple: &str, package: &[String]) -> Vec<String> {
    let rest = match keyword_rest(simple, "from") {
        Some(rest) => rest.trim(),
        None => return Vec::new(),
    };
    let imp_idx = match find_import_keyword(rest) {
        Some(idx) => idx,
        None => return Vec::new(),
    };
    let module_part = rest[..imp_idx].trim();
    let mut names_part = rest[imp_idx + "import".len()..].trim().to_string();
    let dots = module_part.chars().take_while(|c| *c == '.').count();
    let module_str = module_part[dots..].trim();
    let base = if dots == 0 {
        Vec::new()
    } else {
        relative_base(package, dots)
    };
    let mut full = base.join(".");
    if !module_str.is_empty() {
        if !full.is_empty() {
            full.push('.');
        }
        full.push_str(module_str);
    }
    let full = full.trim_matches('.').to_string();
    if full.is_empty() {
        return Vec::new();
    }
    if names_part.starts_with('(') && names_part.ends_with(')') && names_part.len() >= 2 {
        names_part = names_part[1..names_part.len() - 1].trim().to_string();
    }
    let mut names = vec![full.clone()];
    for part in names_part.split(',') {
        let toks: Vec<&str> = part.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        let alias = toks[0];
        if alias == "*" || alias.is_empty() {
            continue;
        }
        names.push(format!("{full}.{alias}"));
    }
    names
}

fn exc_matches(exc: &str) -> bool {
    let e = exc.trim();
    let e = e.strip_prefix('*').unwrap_or(e).trim();
    let toks: Vec<&str> = e.split_whitespace().collect();
    let list = if toks.len() >= 3 && toks[toks.len() - 2] == "as" {
        toks[..toks.len() - 2].join(" ")
    } else {
        e.to_string()
    };
    let inner = if list.starts_with('(') && list.ends_with(')') && list.len() >= 2 {
        list[1..list.len() - 1].to_string()
    } else {
        list
    };
    inner
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .any(|t| {
            let last = t.rsplit('.').next().unwrap_or(t);
            IMPORT_ERRORS.contains(&last)
        })
}

fn record_simple(
    simple: &str,
    stack: &[usize],
    package: &[String],
    imports: &mut Vec<(Vec<String>, Vec<usize>)>,
    raises: &mut Vec<Vec<usize>>,
) {
    let t = simple.trim();
    if t.is_empty() {
        return;
    }
    if keyword_rest(t, "raise").is_some() {
        raises.push(stack.to_vec());
        return;
    }
    if let Some(rest) = keyword_rest(t, "import") {
        for name in parse_import_list(rest) {
            imports.push((vec![name], stack.to_vec()));
        }
        return;
    }
    if keyword_rest(t, "from").is_some() {
        let names = parse_from_statement(t, package);
        if !names.is_empty() {
            imports.push((names, stack.to_vec()));
        }
    }
}

fn record_suite(
    suite: &str,
    stack: &[usize],
    package: &[String],
    imports: &mut Vec<(Vec<String>, Vec<usize>)>,
    raises: &mut Vec<Vec<usize>>,
) {
    for simple in suite.split(';') {
        record_simple(simple, stack, package, imports, raises);
    }
}

fn try_is_guard(try_idx: usize, blocks: &[Block], raises: &[Vec<usize>]) -> bool {
    let matched: Vec<usize> = blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| {
            b.kind == Kind::Handler && b.owner_try == Some(try_idx) && exc_matches(&b.exc)
        })
        .map(|(i, _)| i)
        .collect();
    if matched.is_empty() {
        return false;
    }
    for rstack in raises {
        let Some(p) = rstack.iter().position(|bi| matched.contains(bi)) else {
            continue;
        };
        let inside_func = rstack[p + 1..]
            .iter()
            .any(|bi| blocks[*bi].kind == Kind::Func);
        if !inside_func {
            return false;
        }
    }
    true
}

fn try_covers(stack: &[usize], pos: usize, blocks: &[Block]) -> bool {
    let try_idx = stack[pos];
    if let Some(&next) = stack.get(pos + 1) {
        let is_clause = matches!(blocks[next].kind, Kind::Handler | Kind::TryClause);
        if is_clause && blocks[next].owner_try == Some(try_idx) {
            return false;
        }
    }
    !stack[pos + 1..]
        .iter()
        .any(|bi| blocks[*bi].kind == Kind::Func)
}

fn import_is_optional(stack: &[usize], blocks: &[Block], raises: &[Vec<usize>]) -> bool {
    for (pos, &bi) in stack.iter().enumerate() {
        match blocks[bi].kind {
            Kind::Try if try_is_guard(bi, blocks, raises) && try_covers(stack, pos, blocks) => {
                return true;
            }
            Kind::IfBody if blocks[bi].is_tc => return true,
            _ => {}
        }
    }
    false
}

/// Absolute module names a file imports, minus `try`/`TYPE_CHECKING` guards
/// (upstream `imported_names`; takes source text instead of a path).
pub fn imported_names(source: &str, package: &[String]) -> BTreeSet<String> {
    let lines = logical_lines(source);
    let mut blocks: Vec<Block> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut imports: Vec<(Vec<String>, Vec<usize>)> = Vec::new();
    let mut raises: Vec<Vec<usize>> = Vec::new();

    for line in &lines {
        let clause = clause_of(&line.text);
        while let Some(&top) = stack.last() {
            if line.indent > blocks[top].header_indent {
                break;
            }
            if line.indent == blocks[top].header_indent {
                let continues = match blocks[top].kind {
                    Kind::Try => matches!(
                        clause,
                        LineClause::Except | LineClause::Else | LineClause::Finally
                    ),
                    Kind::IfBody => matches!(clause, LineClause::Elif | LineClause::Else),
                    _ => false,
                };
                if continues {
                    break;
                }
            }
            stack.pop();
        }

        if let Some((head, suite)) = split_header(&line.text) {
            if is_bare_keyword(&head, "try") {
                let id = blocks.len();
                blocks.push(Block {
                    kind: Kind::Try,
                    header_indent: line.indent,
                    owner_try: None,
                    exc: String::new(),
                    is_tc: false,
                });
                stack.push(id);
                record_suite(&suite, &stack, package, &mut imports, &mut raises);
                continue;
            }
            if let Some(rest) = keyword_rest(&head, "except") {
                if top_is(&stack, &blocks, Kind::Try) {
                    let owner = stack.last().copied().unwrap_or(0);
                    let id = blocks.len();
                    blocks.push(Block {
                        kind: Kind::Handler,
                        header_indent: line.indent,
                        owner_try: Some(owner),
                        exc: rest.trim().to_string(),
                        is_tc: false,
                    });
                    stack.push(id);
                }
                record_suite(&suite, &stack, package, &mut imports, &mut raises);
                continue;
            }
            if head == "else" || head == "finally" {
                if top_is(&stack, &blocks, Kind::Try) {
                    let owner = stack.last().copied().unwrap_or(0);
                    let id = blocks.len();
                    blocks.push(Block {
                        kind: Kind::TryClause,
                        header_indent: line.indent,
                        owner_try: Some(owner),
                        exc: String::new(),
                        is_tc: false,
                    });
                    stack.push(id);
                    record_suite(&suite, &stack, package, &mut imports, &mut raises);
                } else if head == "else" && top_is(&stack, &blocks, Kind::IfBody) {
                    stack.pop();
                    let id = blocks.len();
                    blocks.push(Block {
                        kind: Kind::IfElse,
                        header_indent: line.indent,
                        owner_try: None,
                        exc: String::new(),
                        is_tc: false,
                    });
                    stack.push(id);
                    record_suite(&suite, &stack, package, &mut imports, &mut raises);
                } else {
                    record_suite(&suite, &stack, package, &mut imports, &mut raises);
                }
                continue;
            }
            if let Some(rest) = keyword_rest(&head, "elif") {
                if top_is(&stack, &blocks, Kind::IfBody) {
                    stack.pop();
                    let id = blocks.len();
                    blocks.push(Block {
                        kind: Kind::IfBody,
                        header_indent: line.indent,
                        owner_try: None,
                        exc: String::new(),
                        is_tc: is_type_checking(rest.trim()),
                    });
                    stack.push(id);
                }
                record_suite(&suite, &stack, package, &mut imports, &mut raises);
                continue;
            }
            if let Some(rest) = keyword_rest(&head, "if") {
                let id = blocks.len();
                blocks.push(Block {
                    kind: Kind::IfBody,
                    header_indent: line.indent,
                    owner_try: None,
                    exc: String::new(),
                    is_tc: is_type_checking(rest.trim()),
                });
                stack.push(id);
                record_suite(&suite, &stack, package, &mut imports, &mut raises);
                continue;
            }
            if is_def(&head) {
                let id = blocks.len();
                blocks.push(Block {
                    kind: Kind::Func,
                    header_indent: line.indent,
                    owner_try: None,
                    exc: String::new(),
                    is_tc: false,
                });
                stack.push(id);
                record_suite(&suite, &stack, package, &mut imports, &mut raises);
                continue;
            }
            record_suite(&suite, &stack, package, &mut imports, &mut raises);
            continue;
        }
        record_suite(&line.text, &stack, package, &mut imports, &mut raises);
    }

    let mut names = BTreeSet::new();
    for (record_names, record_stack) in &imports {
        if import_is_optional(record_stack, &blocks, &raises) {
            continue;
        }
        for name in record_names {
            names.insert(name.clone());
        }
    }
    names
}

/// Sorted packages that packaged code imports but the wheel would not ship.
/// `tracked` is the `git ls-files -- *.py` list, `include` the pyproject
/// array, `files` the repo-relative contents (upstream `unshipped_imports`).
pub fn unshipped_imports(
    tracked: &[String],
    include: &[String],
    files: &HashMap<String, String>,
) -> Vec<String> {
    let shipped = shipped_packages(include, tracked);
    let mut shipped_files = shipped_file_rels(tracked, &shipped);
    shipped_files.sort();
    let mut regular: BTreeSet<Vec<String>> = BTreeSet::new();
    for rel in tracked {
        if rel.rsplit('/').next() == Some("__init__.py") {
            let parent = parent_package(rel);
            if !parent.is_empty() {
                regular.insert(parent);
            }
        }
    }
    let mut unshipped: BTreeSet<String> = BTreeSet::new();
    for parts in &regular {
        let full = parts.join(".");
        if shipped.contains(&full) {
            continue;
        }
        if !parts.iter().all(|p| is_identifier(p)) {
            continue;
        }
        for i in 1..=parts.len() {
            let prefix = parts[..i].join(".");
            if !shipped.contains(&prefix) && regular.contains(&parts[..i].to_vec()) {
                unshipped.insert(prefix);
                break;
            }
        }
    }
    let mut missing = BTreeSet::new();
    for rel in shipped_files {
        let package = parent_package(rel);
        let source = files
            .get(rel.as_str())
            .map_or("", String::as_str);
        for name in imported_names(source, &package) {
            let parts: Vec<&str> = name.split('.').collect();
            for i in 1..=parts.len() {
                let prefix = parts[..i].join(".");
                if unshipped.contains(&prefix) {
                    missing.insert(prefix);
                }
            }
        }
    }
    missing.into_iter().collect()
}

/// `git ls-files -z -- *.py` under `root` (upstream `_tracked_py`).
pub fn tracked_py_files(root: &Path) -> io::Result<Vec<String>> {
    let output = std::process::Command::new("git")
        .args(["ls-files", "-z", "--", "*.py"])
        .current_dir(root)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git ls-files failed: {}",
            output.status
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect())
}

/// `include` array from `<root>/pyproject.toml`.
pub fn read_include_at_root(root: &Path) -> io::Result<Vec<String>> {
    let text = std::fs::read_to_string(root.join("pyproject.toml"))?;
    Ok(parse_include_patterns(&text))
}

/// End-to-end scan of one checkout (upstream `unshipped_imports(root)`).
pub fn unshipped_imports_at_root(root: &Path) -> io::Result<Vec<String>> {
    let tracked = tracked_py_files(root)?;
    let text = std::fs::read_to_string(root.join("pyproject.toml"))?;
    let include = parse_include_patterns(&text);
    let shipped = shipped_packages(&include, &tracked);
    let mut files = HashMap::new();
    for rel in shipped_file_rels(&tracked, &shipped) {
        let content = std::fs::read_to_string(root.join(rel))?;
        files.insert(rel.clone(), content);
    }
    Ok(unshipped_imports(&tracked, &include, &files))
}

/// Exit code plus report text (upstream `main`: missing list to stderr,
/// `check_packaged_imports: OK` on success).
pub fn report_for(missing: &[String]) -> (i32, String) {
    if missing.is_empty() {
        return (0, "check_packaged_imports: OK\n".to_string());
    }
    let mut out = String::from(
        "Packaged code imports packages the wheel would not ship; add each to [tool.setuptools.packages.find] include in pyproject.toml:\n",
    );
    for name in missing {
        out.push_str(&format!("  {name}\n"));
    }
    (1, out)
}
