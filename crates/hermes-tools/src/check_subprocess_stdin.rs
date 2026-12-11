//! Rust port of `scripts/check_subprocess_stdin.py` @ `a6d60ed` (264 LOC).
//!
//! The upstream script is a CI guard, not a runtime tool: subprocess calls in
//! TUI-context code must pass `stdin=` explicitly so children of the gateway
//! process do not inherit the JSON-RPC stdin fd (issues #14036 / #67639).
//! This module ports the decidable core — [`find_subprocess_calls`] plus the
//! directory/allowlist policy constants — so registry and CI tooling can reuse
//! it. Filesystem walking and process exit codes stay with the caller.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream parses with Python `ast`; this module uses a lexical scan
//!   (string/comment aware, bracket balanced) with no Python dependency.
//!   Attribute chains may carry whitespace around the dot and before the
//!   paren. Anything needing more than a same-file `name = ...` /
//!   `def name(...)` helper is reported, matching the upstream fail-closed
//!   direction for unknown helpers.
//! - Upstream reports an unparsable file as one `SyntaxError` violation. The
//!   lexical scan still flags recognizable calls in such files and reports an
//!   unclosed call at its start line; fully unrecognizable content yields no
//!   violation. Callers needing the exact `SyntaxError` row run upstream.
//! - Calls nested inside f-string replacement fields are not flagged;
//!   upstream `ast.walk` sees them. No in-tree TUI-context call uses that.
//! - A `"stdin"` string literal anywhere inside a `**` splat expression or a
//!   helper definition counts as setting stdin (upstream only counts dict
//!   keys, subscript stores, and `setdefault`); a `"stdin"` value or comment
//!   mention there is a theoretical false-safe.

/// Directories that run inside the TUI gateway child process.
pub const TUI_CONTEXT_DIRS: &[&str] = &[
    "agent/",
    "tools/",
    "browser/",
    "speech/",
    "approval/",
    "bots/",
    "terminal_backends/",
    "plugins/",
    "tui_gateway/",
    "optional-skills/",
];

/// Files with an intentional stdin inheritance, exempted whole-file.
pub const KNOWN_SAFE: &[&str] = &[
    "agent/shell_hooks.py",
    "plugins/security-guidance/patterns.py",
];

/// Inline marker exempting a single call from the check.
pub const EXEMPT_MARKER: &str = "noqa: subprocess-stdin";

/// Directory names skipped at any depth below a context dir.
pub const SKIP_DIRS: &[&str] = &["tests"];

/// Hint printed for `--fix`, unchanged from upstream.
pub const FIX_HINT: &str = "Add stdin=subprocess.DEVNULL to each call above.";

/// Exit codes of the upstream script.
pub const EXIT_OK: i32 = 0;
/// Exit codes of the upstream script.
pub const EXIT_VIOLATIONS: i32 = 1;
/// Exit codes of the upstream script.
pub const EXIT_ERROR: i32 = 2;

/// One subprocess call missing an explicit `stdin=`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// Path as passed to [`find_subprocess_calls`].
    pub file: String,
    /// 1-based line number where the call starts.
    pub line: usize,
    /// First source line of the call, stripped, cut to 120 chars.
    pub snippet: String,
}

/// Upstream `_INHERITING_CALLS`: `(owner, attr)` pairs that inherit stdin.
pub fn is_inheriting_call(owner: &str, attr: &str) -> bool {
    match owner {
        "subprocess" => {
            matches!(attr, "run" | "Popen" | "call" | "check_output" | "check_call")
        }
        "os" => attr == "system",
        "asyncio" => matches!(
            attr,
            "create_subprocess_exec" | "create_subprocess_shell"
        ),
        _ => false,
    }
}

/// Whole-file exemption (`KNOWN_SAFE`); separators normalized to `/`.
pub fn is_known_safe(path: &str) -> bool {
    let normalized = path.replace('\\', "/");
    KNOWN_SAFE.iter().any(|safe| *safe == normalized)
}

/// `SKIP_DIRS & set(path parts)` for a path relative to a context dir.
pub fn relative_has_skip_dir(rel_to_context: &str) -> bool {
    rel_to_context
        .split(['/', '\\'])
        .any(|part| SKIP_DIRS.contains(&part))
}

/// Plugin-root test filter: `conftest.py` by name or anything under `tests/`.
pub fn is_plugin_test_file(path: &str) -> bool {
    let normalized = path.replace('\\', "/");
    let is_conftest = match normalized.rsplit('/').next() {
        Some(name) => name == "conftest.py",
        None => false,
    };
    is_conftest || normalized.contains("/tests/")
}

/// Find all inheriting calls missing `stdin=` in Python `content`.
///
/// Returns one [`Violation`] per unsafe call, ordered by line, mirroring
/// upstream `find_subprocess_calls`.
pub fn find_subprocess_calls(content: &str, filepath: &str) -> Vec<Violation> {
    let bytes = content.as_bytes();
    let n = bytes.len();
    let mask = compute_code_mask(content);
    let starts = line_starts(content);
    let lines: Vec<&str> = content.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if let Some((owner_at, open)) = match_call_at(bytes, &mask, i) {
            let start_line = line_of(&starts, owner_at) + 1;
            match find_matching_paren(bytes, open) {
                Some(close) => {
                    let end_line = line_of(&starts, close) + 1;
                    let args = &content[open + 1..close];
                    if !call_is_safe(args, content) && !is_exempt(&lines, start_line, end_line)
                    {
                        out.push(Violation {
                            file: filepath.to_string(),
                            line: start_line,
                            snippet: snippet_of(&lines, start_line),
                        });
                    }
                }
                None => {
                    // Unclosed call: fail closed at its start line.
                    if !is_exempt(&lines, start_line, start_line) {
                        out.push(Violation {
                            file: filepath.to_string(),
                            line: start_line,
                            snippet: snippet_of(&lines, start_line),
                        });
                    }
                }
            }
        }
        i += 1;
    }
    out
}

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

fn indent_width(line: &str) -> usize {
    line.bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count()
}

/// Try to match an inheriting call at `i`; returns `(owner_start, open_paren)`.
fn match_call_at(bytes: &[u8], mask: &[bool], i: usize) -> Option<(usize, usize)> {
    if !mask[i] || (i > 0 && is_ident_byte(bytes[i - 1])) {
        return None;
    }
    const OWNERS: &[(&str, &[&str])] = &[
        (
            "subprocess",
            &["run", "Popen", "call", "check_output", "check_call"],
        ),
        ("os", &["system"]),
        (
            "asyncio",
            &["create_subprocess_exec", "create_subprocess_shell"],
        ),
    ];
    for (owner, attrs) in OWNERS {
        let ob = owner.as_bytes();
        if bytes.len() - i < ob.len() || &bytes[i..i + ob.len()] != ob {
            continue;
        }
        let mut j = i + ob.len();
        if j < bytes.len() && is_ident_byte(bytes[j]) {
            continue;
        }
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b'.' {
            continue;
        }
        j += 1;
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
            j += 1;
        }
        for attr in *attrs {
            let ab = attr.as_bytes();
            if bytes.len() - j < ab.len() || &bytes[j..j + ab.len()] != ab {
                continue;
            }
            let mut k = j + ab.len();
            if k < bytes.len() && is_ident_byte(bytes[k]) {
                continue;
            }
            while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < bytes.len() && bytes[k] == b'(' && mask[k] {
                return Some((i, k));
            }
        }
        return None;
    }
    None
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

/// Top-level comma-separated `(start, end)` byte ranges of call arguments.
fn split_top_level(args: &str) -> Vec<(usize, usize)> {
    let bytes = args.as_bytes();
    let n = bytes.len();
    let mut parts = Vec::new();
    let mut depth: i32 = 0;
    let mut start = 0;
    let mut i = 0;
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
            depth -= 1;
            i += 1;
        } else if b == b',' && depth == 0 {
            parts.push((start, i));
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    parts.push((start, n));
    parts
}

/// Bare `name=` keyword of one argument segment, if it is a keyword argument.
fn keyword_name(segment: &str) -> Option<&str> {
    let bytes = segment.as_bytes();
    let n = bytes.len();
    let mut depth: i32 = 0;
    let mut i = 0;
    while i < n {
        let b = bytes[i];
        if b == b'#' {
            break;
        } else if b == b'\'' || b == b'"' {
            i = string_end(bytes, i);
        } else if b == b'(' || b == b'[' || b == b'{' {
            depth += 1;
            i += 1;
        } else if b == b')' || b == b']' || b == b'}' {
            depth -= 1;
            i += 1;
        } else if b == b'=' && depth == 0 {
            let prev = if i > 0 { bytes[i - 1] } else { b' ' };
            let next = if i + 1 < n { bytes[i + 1] } else { b' ' };
            if matches!(prev, b'=' | b'!' | b'<' | b'>' | b':') || next == b'=' {
                i += 1;
                continue;
            }
            let name = segment[..i].trim();
            if name.is_empty() {
                return None;
            }
            if !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            {
                return None;
            }
            match name.bytes().next() {
                Some(c) if c.is_ascii_digit() => return None,
                _ => {}
            }
            return Some(name);
        } else {
            i += 1;
        }
    }
    None
}

/// `word =` outside strings/comments, with `==` excluded.
fn contains_kw_assign(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let wb = word.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        let b = bytes[i];
        if b == b'#' {
            i = skip_comment(bytes, i);
            continue;
        }
        if b == b'\'' || b == b'"' {
            i = string_end(bytes, i);
            continue;
        }
        if i + wb.len() <= n
            && &bytes[i..i + wb.len()] == wb
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
        {
            let mut j = i + wb.len();
            if j >= n || !is_ident_byte(bytes[j]) {
                while j < n && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < n && bytes[j] == b'=' && (j + 1 >= n || bytes[j + 1] != b'=') {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Upstream `_sets_stdin`: keyword, dict-literal key, subscript store, or
/// `setdefault("stdin", ...)` — approximated textually, code-aware.
fn sets_stdin_in_text(text: &str) -> bool {
    if text.contains("\"stdin\"") || text.contains("'stdin'") {
        return true;
    }
    contains_kw_assign(text, "stdin")
}

/// Statement starting at `rhs_text`, extended across bracket-open and
/// backslash-continued lines.
fn logical_statement(rhs_text: &str) -> String {
    let mut out = String::new();
    let mut depth: i32 = 0;
    for line in rhs_text.split('\n') {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'#' {
                break;
            } else if b == b'\'' || b == b'"' {
                i = string_end(bytes, i);
            } else if b == b'(' || b == b'[' || b == b'{' {
                depth += 1;
                i += 1;
            } else if b == b')' || b == b']' || b == b'}' {
                depth -= 1;
                i += 1;
            } else {
                i += 1;
            }
        }
        if depth <= 0 && !line.trim_end().ends_with('\\') {
            break;
        }
    }
    out
}

/// Upstream `_definition_sets_stdin`: `name` is assigned or defined in the
/// file and that definition's own text sets `stdin=`.
fn definition_sets_stdin(content: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let bytes = content.as_bytes();
    let n = bytes.len();
    let nb = name.as_bytes();
    let mask = compute_code_mask(content);
    let starts = line_starts(content);
    let lines: Vec<&str> = content.split('\n').collect();
    let mut i = 0;
    while i < n {
        let is_word = i + nb.len() <= n
            && &bytes[i..i + nb.len()] == nb
            && (i == 0 || !matches!(bytes[i - 1], b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.'))
            && (i + nb.len() >= n || !is_ident_byte(bytes[i + nb.len()]));
        if mask[i] && is_word {
            // `name = ...` / `name: T = ...` assignment.
            let mut j = i + nb.len();
            while j < n && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            let mut rhs = j;
            let mut found = false;
            if rhs < n && bytes[rhs] == b':' && mask[rhs] {
                rhs += 1;
                while rhs < n && bytes[rhs] != b'\n' {
                    if bytes[rhs] == b'=' && mask[rhs] {
                        found = true;
                        break;
                    }
                    rhs += 1;
                }
            } else if rhs < n && bytes[rhs] == b'=' && mask[rhs] {
                found = true;
            }
            if found
                && (rhs + 1 >= n || bytes[rhs + 1] != b'=')
                && (rhs == 0 || !matches!(bytes[rhs - 1], b'=' | b'!' | b'<' | b'>'))
                && sets_stdin_in_text(&logical_statement(&content[rhs + 1..]))
            {
                return true;
            }
        }
        i += 1;
    }
    // `def name(` / `async def name(` helpers.
    let mut d = 0;
    while d < n {
        if mask[d]
            && d + 3 <= n
            && &bytes[d..d + 3] == b"def"
            && (d == 0 || !is_ident_byte(bytes[d - 1]))
            && (d + 3 >= n || !is_ident_byte(bytes[d + 3]))
        {
            let mut k = d + 3;
            while k < n && (bytes[k] == b' ' || bytes[k] == b'\t') {
                k += 1;
            }
            if k + nb.len() <= n
                && &bytes[k..k + nb.len()] == nb
                && (k + nb.len() >= n || !is_ident_byte(bytes[k + nb.len()]))
            {
                let mut q = k + nb.len();
                while q < n && (bytes[q] == b' ' || bytes[q] == b'\t') {
                    q += 1;
                }
                if q < n && bytes[q] == b'(' && mask[q] {
                    if def_body_sets_stdin(content, &starts, &lines, q) {
                        return true;
                    }
                }
            }
        }
        d += 1;
    }
    false
}

/// Body of the `def` whose parameter list opens at `paren`, same-line
/// remainder plus the indented block; true when it sets `stdin=`.
fn def_body_sets_stdin(
    content: &str,
    starts: &[usize],
    lines: &[&str],
    paren: usize,
) -> bool {
    let bytes = content.as_bytes();
    let close = match find_matching_paren(bytes, paren) {
        Some(c) => c,
        None => return false,
    };
    let mut k = close + 1;
    while k < bytes.len() && bytes[k].is_ascii_whitespace() {
        k += 1;
    }
    if k >= bytes.len() || bytes[k] != b':' {
        return false;
    }
    let header_line = line_of(starts, k);
    let def_line = line_of(starts, paren);
    let def_indent = indent_width(lines[def_line]);
    let mut body = String::new();
    let col = k + 1 - starts[header_line];
    body.push_str(&lines[header_line][col..]);
    for line in lines.iter().skip(header_line + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            body.push('\n');
            body.push_str(line);
        } else if indent_width(line) > def_indent {
            body.push('\n');
            body.push_str(line);
        } else {
            break;
        }
    }
    sets_stdin_in_text(&body)
}

/// Upstream `_call_is_safe`: direct `stdin=`/`input=`, an inline splat that
/// sets it, or a `**name` helper defined with it in the same file.
fn call_is_safe(args: &str, content: &str) -> bool {
    for (s, e) in split_top_level(args) {
        let part = args[s..e].trim();
        if part.is_empty() {
            continue;
        }
        if let Some(splat) = part.strip_prefix("**") {
            let expr = splat.trim();
            if sets_stdin_in_text(expr) {
                return true;
            }
            let mut len = 0;
            for c in expr.bytes() {
                if c.is_ascii_alphanumeric() || c == b'_' {
                    len += 1;
                } else {
                    break;
                }
            }
            if len > 0 && (expr.as_bytes()[0].is_ascii_alphabetic() || expr.as_bytes()[0] == b'_')
            {
                if definition_sets_stdin(content, &expr[..len]) {
                    return true;
                }
            }
        } else if let Some(star) = part.strip_prefix('*') {
            // `*args` with an inline stdin-setting expression.
            if sets_stdin_in_text(star) {
                return true;
            }
        } else if let Some(keyword) = keyword_name(part) {
            if keyword == "stdin" || keyword == "input" {
                return true;
            }
        }
    }
    false
}

fn is_exempt(lines: &[&str], start_line: usize, end_line: usize) -> bool {
    let lo = start_line
        .saturating_sub(1)
        .saturating_sub(4);
    let hi = end_line.min(lines.len());
    if lo >= hi {
        return false;
    }
    lines[lo..hi].iter().any(|l| l.contains(EXEMPT_MARKER))
}

fn snippet_of(lines: &[&str], start_line: usize) -> String {
    lines
        .get(start_line.saturating_sub(1))
        .map(|s| s.trim().chars().take(120).collect())
        .unwrap_or_default()
}
