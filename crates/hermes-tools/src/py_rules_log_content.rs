//! HX017: user content or identity logged at INFO+, ported from
//! `scripts/code_health/py_rules_log_content.py` @ a6d60ed (93 LOC).
//!
//! Upstream is a heuristic AST checker registered as `CHECKERS["HX017"]`. A
//! `logger.info/warning/error/critical/exception` (or any receiver whose
//! dotted name contains `log`) call is flagged when any positional argument,
//! or a value interpolated into an f-string / `%` message, IS a value named
//! like a message body or a person: `text`, `body`, `content`, `subject`,
//! `caption`, any `*_text` local, `user_name`, `display_name`, `sender_name`,
//! an e-mail address or phone number. The value may be sliced, `or`-ed with
//! a default, wrapped in `str`/`repr`/`json.dumps` or passed through a string
//! method (`.strip()`, `.replace(...)`): those still print it. `len(text)`,
//! `bool(...)`, a hash or redaction helper call is not flagged, and neither
//! is an HTTP payload read off a response or error object (`resp.text`,
//! `exc.body`) or named for one (`error_text`, `stderr_text`).
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream walks a canonicalized Python AST (`canonical_tree` resolves
//!   `import logging as l` and local shadowing per lexical scope). Here the
//!   same policy runs textually over logical source lines (bracket
//!   continuations joined): no Python parser runs in the Rust tree, and a
//!   log call whose receiver and argument sit on different logical lines can
//!   miss. Import aliasing does not matter here (receivers are matched by
//!   the `log` substring, not by import), and local shadowing does not apply
//!   (names are judged textually, like upstream's heuristic).
//! - Only `%`, `+`, `*` are treated as text-yielding `BinOp` forms (`"a" % b`,
//!   `"a" + text`, `text * 2`). Other `BinOp` operators (`-`, `/`, `//`,
//!   `**`, shifts, bitwise) yield numbers, not log text, and are ignored.
//! - `print(...)`, `logger.debug(...)`, keyword arguments (`msg=text`), and
//!   containers (`[text]`, `(text,)`, `{"k": text}`) never flag, matching
//!   upstream (it checks positional `node.args` only and has no
//!   `List`/`Tuple`/`Dict` case except for the `%`-right tuple).
//! - Rule metadata (id `HX017`, `gateway/*` + `plugins/platforms/*` scope,
//!   grandfathering, `# health: allow` waivers) lives in the check engine
//!   (`config.py`, `py_rules.CHECKERS`), not in this leaf.

/// Checker id in the upstream config table.
pub const CHECKER_ID: &str = "HX017";
/// Alias kept because sibling leaves expose `RULE_ID`.
pub const RULE_ID: &str = "HX017";
/// Log levels judged (`_LEVELS` upstream). `debug` is intentionally absent.
pub const LEVELS: &[&str] = &["info", "warning", "warn", "error", "critical", "exception"];
/// Calls whose single first argument still prints (`_PASSTHROUGH_CALLS`).
const PASSTHROUGH_CALLS: &[&str] = &["str", "repr", "dumps", "json.dumps", "format"];
/// String methods that return the receiver's text (`_STRING_METHODS`).
const STRING_METHODS: &[&str] = &[
    "strip", "lstrip", "rstrip", "lower", "upper", "casefold", "title", "replace", "encode",
    "decode", "expandtabs",
];

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// True for `[A-Za-z_]\w*`.
pub fn is_identifier(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || !is_ident_start(b[0]) {
        return false;
    }
    b[1..].iter().all(|c| is_ident_continue(*c))
}

/// `_CONTENT.fullmatch` (case-insensitive) without the `regex` lookahead:
///
/// `text|body|content|subject|caption|<prefix>_text|transcript|username|`
/// `user_name|user_display|display_name|sender_name|nickname|first_name|`
/// `last_name|full_name|sender_addr|from_addr|to_addr|email|email_address|`
/// `sender_email|from_number|to_number|phone|phone_number`,
/// where `<prefix>_text` is rejected when it starts with `error_`, `err_`,
/// `stderr_`, `stdout_`, `body_`, `status_`, `resp_` or `response_`.
pub fn is_content_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "text" | "body" | "content" | "subject" | "caption" | "transcript" | "username"
        | "user_name" | "user_display" | "display_name" | "sender_name" | "nickname"
        | "first_name" | "last_name" | "full_name" | "sender_addr" | "from_addr" | "to_addr"
        | "email" | "email_address" | "sender_email" | "from_number" | "to_number" | "phone"
        | "phone_number" => true,
        _ => {
            if lower.ends_with("_text") && lower.len() > 5 {
                // `(?!(?:error|err|stderr|stdout|body|status|resp|response)_)` at the start.
                !(lower.starts_with("error_")
                    || lower.starts_with("err_")
                    || lower.starts_with("stderr_")
                    || lower.starts_with("stdout_")
                    || lower.starts_with("body_")
                    || lower.starts_with("status_")
                    || lower.starts_with("resp_")
                    || lower.starts_with("response_"))
            } else {
                false
            }
        }
    }
}

/// `_TRANSPORT.fullmatch` (case-insensitive): a base whose `.text` / `.body`
/// / `.content` is the remote side's answer, not a user's message.
pub fn is_transport_base(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "resp" | "response" | "res" | "r" | "http_response" | "raw_response" | "exc" | "err"
            | "error"
            | "e"
            | "ex"
    )
}

// ---------------------------------------------------------------------------
// Small string-aware scanner helpers (all byte-index based; ASCII delimiters
// never occur inside multi-byte UTF-8 sequences).
// ---------------------------------------------------------------------------

fn scan_depth_delta(line: &str, triple: &mut (bool, bool)) -> i32 {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut delta = 0;
    let mut single = false;
    let mut double = false;
    while i < n {
        if triple.0 {
            if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
                triple.0 = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if triple.1 {
            if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                triple.1 = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'#' {
            break;
        }
        if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
            triple.0 = true;
            i += 3;
            continue;
        }
        if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
            triple.1 = true;
            i += 3;
            continue;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => delta += 1,
            b')' | b']' | b'}' => delta -= 1,
            _ => {}
        }
        i += 1;
    }
    delta
}

/// Join bracket continuations so a multi-line call is judged once at its
/// start line. Returns `(start_lineno_1based, logical_text)`.
fn logical_lines(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut start = 1;
    let mut depth: i32 = 0;
    let mut triple = (false, false);
    let mut started = false;
    for (idx, line) in src.lines().enumerate() {
        let lineno = idx + 1;
        if !started {
            start = lineno;
            started = true;
        }
        depth += scan_depth_delta(line, &mut triple);
        buf.push_str(line);
        buf.push('\n');
        if depth <= 0 && !triple.0 && !triple.1 {
            out.push((start, std::mem::take(&mut buf)));
            depth = 0;
            started = false;
        }
    }
    if !buf.is_empty() {
        out.push((start, buf));
    }
    out
}

/// Find the closer matching `open_idx` (`(`, `[` or `{`), skipping strings
/// and `#` comments. Returns the byte index of the closer.
fn find_matching(s: &str, open_idx: usize) -> Option<usize> {
    let b = s.as_bytes();
    if open_idx >= b.len() {
        return None;
    }
    let (open, close) = match b[open_idx] {
        b'(' => (b'(', b')'),
        b'[' => (b'[', b']'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 0;
    let mut i = open_idx;
    let n = b.len();
    let mut single = false;
    let mut double = false;
    let mut tsingle = false;
    let mut tdouble = false;
    while i < n {
        if tsingle {
            if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
                tsingle = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if tdouble {
            if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                tdouble = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'#' {
            // `#` outside strings runs to end of line; the logical line may
            // hold `\n`, so skip to the newline.
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
            tsingle = true;
            i += 3;
            continue;
        }
        if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
            tdouble = true;
            i += 3;
            continue;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        if b[i] == open {
            depth += 1;
        } else if b[i] == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Split on top-level `sep` (depth 0, outside strings/comments).
fn split_top_level(s: &str, sep: u8) -> Vec<String> {
    let b = s.as_bytes();
    let n = b.len();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth: i32 = 0;
    let mut i = 0;
    let mut single = false;
    let mut double = false;
    let mut tsingle = false;
    let mut tdouble = false;
    while i < n {
        if tsingle {
            if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
                tsingle = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if tdouble {
            if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                tdouble = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'#' {
            break;
        }
        if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
            tsingle = true;
            i += 3;
            continue;
        }
        if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
            tdouble = true;
            i += 3;
            continue;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && b[i] == sep {
            parts.push(s[start..i].to_string());
            start = i + 1;
        }
        i += 1;
    }
    parts.push(s[start..].to_string());
    parts
}

fn is_word_boundary(b: &[u8], idx: usize, len: usize) -> bool {
    let left = idx == 0 || !is_ident_continue(b[idx - 1]);
    let right = idx + len >= b.len() || !is_ident_continue(b[idx + len]);
    left && right
}

/// Split on top-level `or` / `and` (whole words). Returns `None` when absent.
fn split_boolop(s: &str) -> Option<Vec<String>> {
    let b = s.as_bytes();
    let n = b.len();
    let mut depth: i32 = 0;
    let mut i = 0;
    let mut single = false;
    let mut double = false;
    let mut tsingle = false;
    let mut tdouble = false;
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    while i < n {
        if tsingle {
            if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
                tsingle = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if tdouble {
            if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                tdouble = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'#' {
            break;
        }
        if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
            tsingle = true;
            i += 3;
            continue;
        }
        if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
            tdouble = true;
            i += 3;
            continue;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
                continue;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
                continue;
            }
            _ => {}
        }
        if depth == 0 {
            if i + 2 <= n && b[i] == b'o' && b[i + 1] == b'r' && is_word_boundary(b, i, 2) {
                cuts.push((i, 2));
                i += 2;
                continue;
            }
            if i + 3 <= n && b[i] == b'a' && b[i + 1] == b'n' && b[i + 2] == b'd' && is_word_boundary(b, i, 3) {
                cuts.push((i, 3));
                i += 3;
                continue;
            }
        }
        i += 1;
    }
    if cuts.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    let mut start = 0;
    for (pos, len) in cuts {
        parts.push(s[start..pos].to_string());
        start = pos + len;
    }
    parts.push(s[start..].to_string());
    Some(parts)
}

/// Find top-level `if` … `else` for an `IfExp` (`body if cond else orelse`).
fn split_ifexp(s: &str) -> Option<(String, String)> {
    let b = s.as_bytes();
    let n = b.len();
    let mut depth: i32 = 0;
    let mut i = 0;
    let mut single = false;
    let mut double = false;
    let mut tsingle = false;
    let mut tdouble = false;
    let mut if_pos: Option<usize> = None;
    while i < n {
        if tsingle {
            if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
                tsingle = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if tdouble {
            if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                tdouble = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'#' {
            break;
        }
        if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
            tsingle = true;
            i += 3;
            continue;
        }
        if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
            tdouble = true;
            i += 3;
            continue;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0
            && if_pos.is_none()
            && i + 2 <= n
            && b[i] == b'i'
            && b[i + 1] == b'f'
        {
            if is_word_boundary(b, i, 2) {
                if_pos = Some(i);
                i += 2;
                continue;
            }
        }
        if depth == 0
            && if_pos.is_some()
            && i + 4 <= n
            && b[i] == b'e'
            && b[i + 1] == b'l'
            && b[i + 2] == b's'
            && b[i + 3] == b'e'
        {
            if is_word_boundary(b, i, 4) {
                let ip = if_pos.unwrap();
                return Some((s[..ip].to_string(), s[i + 4..].to_string()));
            }
        }
        i += 1;
    }
    None
}

/// Find the first top-level `%`, `+` or `*` BinOp operator.
fn split_binop(s: &str) -> Option<(String, String)> {
    let b = s.as_bytes();
    let n = b.len();
    let mut depth: i32 = 0;
    let mut i = 0;
    let mut single = false;
    let mut double = false;
    let mut tsingle = false;
    let mut tdouble = false;
    while i < n {
        if tsingle {
            if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
                tsingle = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if tdouble {
            if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                tdouble = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'#' {
            break;
        }
        if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
            tsingle = true;
            i += 3;
            continue;
        }
        if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
            tdouble = true;
            i += 3;
            continue;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            if b[i] == b'%' {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = if i + 1 < n { b[i + 1] } else { b' ' };
                if prev != b'%' && prev != b'=' && next != b'%' && next != b'=' {
                    return Some((s[..i].to_string(), s[i + 1..].to_string()));
                }
            }
            if b[i] == b'+' {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = if i + 1 < n { b[i + 1] } else { b' ' };
                if prev != b'+' && prev != b'=' && next != b'+' && next != b'=' {
                    // `a == b` / `a != b` / `a >= b` never reach here (`+`
                    // is distinct), but `+=` must not split.
                    return Some((s[..i].to_string(), s[i + 1..].to_string()));
                }
            }
            if b[i] == b'*' {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = if i + 1 < n { b[i + 1] } else { b' ' };
                if prev != b'*' && prev != b'=' && next != b'*' && next != b'=' {
                    return Some((s[..i].to_string(), s[i + 1..].to_string()));
                }
            }
        }
        i += 1;
    }
    None
}

/// Strip one outer `(...)` pair when it wraps the whole expression.
fn strip_one_outer_paren(s: &str) -> Option<&str> {
    let t = s.trim();
    if !t.starts_with('(') || !t.ends_with(')') {
        return None;
    }
    // First `(` outside strings/comments (the trimmed text starts with one,
    // so this is the leading run after whitespace).
    let start = first_code_paren(s)?;
    let end = last_code_paren(s)?;
    if find_matching(s, start)? == end {
        let inner = &s[start + 1..end];
        if inner.trim().is_empty() {
            return None;
        }
        if s[end + 1..].trim().is_empty() {
            return Some(inner);
        }
    }
    None
}

/// Byte index of the first `(` outside strings/comments, if any.
fn first_code_paren(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut single = false;
    let mut double = false;
    while i < n {
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'#' {
            return None;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        if b[i] == b'(' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Byte index of the last `)` outside strings/comments, if any.
fn last_code_paren(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut last: Option<usize> = None;
    let mut i = 0;
    let n = b.len();
    let mut single = false;
    let mut double = false;
    while i < n {
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'#' {
            break;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        if b[i] == b')' {
            last = Some(i);
        }
        i += 1;
    }
    last
}

/// If `s` is a Python string literal, return `(is_fstring, inner_quote_len)`.
fn string_literal_prefix(s: &str) -> Option<(bool, usize)> {
    let t = s.trim();
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        i += 1;
    }
    let prefix = t[..i].to_ascii_lowercase();
    let rest = &t[i..];
    let is_f = prefix.contains('f');
    // Only string prefixes may precede a quote.
    if !prefix.is_empty()
        && !prefix.chars().all(|c| matches!(c, 'f' | 'r' | 'b' | 'u'))
    {
        return None;
    }
    if rest.starts_with("\"\"\"") || rest.starts_with("'''") {
        Some((is_f, 3))
    } else if rest.starts_with('"') || rest.starts_with('\'') {
        Some((is_f, 1))
    } else {
        None
    }
}

fn is_string_literal(s: &str) -> bool {
    let t = s.trim();
    let Some((_, qlen)) = string_literal_prefix(t) else {
        return false;
    };
    // Find the opening quote in the trimmed text.
    let ti = t.find(|c| c == '\'' || c == '"')?;
    let quote: String = t[ti..ti + qlen].to_string();
    t.trim_end().ends_with(&quote)
}

fn is_fstring(s: &str) -> bool {
    let Some((is_f, _)) = string_literal_prefix(s) else {
        return false;
    };
    is_f && is_string_literal(s)
}

/// Raw inner text of an f-string literal (between its outer quotes).
fn fstring_body(s: &str) -> Option<&str> {
    let t = s.trim();
    let (_, qlen) = string_literal_prefix(t)?;
    let ti = t.find(|c| c == '\'' || c == '"')?;
    let body_start = ti + qlen;
    // Closing quote is the last occurrence of the same run.
    let quote = &t[ti..ti + qlen];
    let end = t.rfind(quote)?;
    if end < body_start {
        return None;
    }
    Some(&t[body_start..end])
}

/// `{...}` interpolations of an f-string body (`{{`/`}}` are literals).
fn f_interpolations(body: &str) -> Vec<String> {
    let b = body.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if b[i] == b'{' {
            if i + 1 < n && b[i + 1] == b'{' {
                i += 2;
                continue;
            }
            let mut depth = 1;
            let mut j = i + 1;
            let mut single = false;
            let mut double = false;
            while j < n && depth > 0 {
                if single {
                    if b[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if b[j] == b'\'' {
                        single = false;
                    }
                    j += 1;
                    continue;
                }
                if double {
                    if b[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if b[j] == b'"' {
                        double = false;
                    }
                    j += 1;
                    continue;
                }
                if b[j] == b'\'' {
                    single = true;
                    j += 1;
                    continue;
                }
                if b[j] == b'"' {
                    double = true;
                    j += 1;
                    continue;
                }
                if b[j] == b'{' {
                    depth += 1;
                } else if b[j] == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                j += 1;
            }
            if depth == 0 {
                out.push(body[i + 1..j].to_string());
                i = j + 1;
            } else {
                break;
            }
        } else if b[i] == b'}' {
            if i + 1 < n && b[i + 1] == b'}' {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Strip `!r`/`!s`/`!a` and `:format-spec` from an f-string interpolation.
fn strip_format_spec(code: &str) -> String {
    let b = code.as_bytes();
    let n = b.len();
    let mut depth: i32 = 0;
    let mut i = 0;
    let mut single = false;
    let mut double = false;
    while i < n {
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && (b[i] == b'!' || b[i] == b':') {
            return code[..i].to_string();
        }
        i += 1;
    }
    code.to_string()
}

/// Plain (non-f) string inner content for `getattr(obj, 'name')`.
fn unquote(s: &str) -> Option<String> {
    let t = s.trim();
    let (is_f, qlen) = string_literal_prefix(t)?;
    if is_f {
        return None;
    }
    let ti = t.find(|c| c == '\'' || c == '"')?;
    let quote = &t[ti..ti + qlen];
    let end = t.rfind(quote)?;
    if end <= ti {
        return None;
    }
    Some(t[ti + qlen..end].to_string())
}

fn is_number(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let t = t.strip_prefix(['+', '-']).unwrap_or(t);
    if t.is_empty() {
        return false;
    }
    // `0x..`, `0o..`, `0b..`, decimal, float: first char digit or `.digit`.
    let b = t.as_bytes();
    if b[0].is_ascii_digit() {
        return true;
    }
    b[0] == b'.' && b.len() > 1 && b[1].is_ascii_digit()
}

/// Base of a trailing `[...]` subscript (`None` when not a subscript).
fn subscript_base(s: &str) -> Option<String> {
    let t = s.trim();
    if !t.ends_with(']') {
        return None;
    }
    let end = s.rfind(']')?;
    // Find the `[` matching the final `]`: scan for candidates at depth 0.
    // Walk backwards counting closes: simpler to scan forward for every `[`
    // and keep the one whose match is `end`.
    let mut last: Option<usize> = None;
    let bytes = s.as_bytes();
    let mut i = 0;
    // Reuse the string-aware scan: find each `[` outside strings.
    let mut single = false;
    let mut double = false;
    let mut tsingle = false;
    let mut tdouble = false;
    let mut depth: i32 = 0;
    while i < bytes.len() {
        if tsingle {
            if i + 2 < bytes.len()
                && bytes[i] == b'\''
                && bytes[i + 1] == b'\''
                && bytes[i + 2] == b'\''
            {
                tsingle = false;
                i += 3;
            } else if bytes[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if tdouble {
            if i + 2 < bytes.len()
                && bytes[i] == b'"'
                && bytes[i + 1] == b'"'
                && bytes[i + 2] == b'"'
            {
                tdouble = false;
                i += 3;
            } else if bytes[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if single {
            if bytes[i] == b'\\' {
                i += 2;
            } else if bytes[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if bytes[i] == b'\\' {
                i += 2;
            } else if bytes[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'#' {
            break;
        }
        if i + 2 < bytes.len()
            && bytes[i] == b'\''
            && bytes[i + 1] == b'\''
            && bytes[i + 2] == b'\''
        {
            tsingle = true;
            i += 3;
            continue;
        }
        if i + 2 < bytes.len()
            && bytes[i] == b'"'
            && bytes[i + 1] == b'"'
            && bytes[i + 2] == b'"'
        {
            tdouble = true;
            i += 3;
            continue;
        }
        if bytes[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if bytes[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        if bytes[i] == b'(' || bytes[i] == b'[' || bytes[i] == b'{' {
            if bytes[i] == b'[' && depth == 0 {
                // Candidate: does it match `end`?
                if find_matching(s, i) == Some(end) {
                    last = Some(i);
                }
            }
            depth += 1;
        } else if bytes[i] == b')' || bytes[i] == b']' || bytes[i] == b'}' {
            depth -= 1;
        }
        i += 1;
    }
    last.map(|pos| s[..pos].to_string())
}

/// Outermost call split: `(func, args_inner)` when the trailing `)` matches
/// an opening `(` and the call has the whole-expression span.
fn parse_outer_call(s: &str) -> Option<(String, String)> {
    let t = s.trim();
    if !t.ends_with(')') {
        return None;
    }
    let end = s.rfind(')')?;
    // Trailing code after the final `)` (besides whitespace) means this is
    // not an outermost call (e.g. `f(x) + 1`, handled as BinOp first).
    if !s[end + 1..].trim().is_empty() {
        return None;
    }
    // Find the `(` that matches `end` by testing candidates.
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut single = false;
    let mut double = false;
    let mut tsingle = false;
    let mut tdouble = false;
    let mut depth: i32 = 0;
    let mut candidate: Option<usize> = None;
    while i < bytes.len() {
        if tsingle {
            if i + 2 < bytes.len()
                && bytes[i] == b'\''
                && bytes[i + 1] == b'\''
                && bytes[i + 2] == b'\''
            {
                tsingle = false;
                i += 3;
            } else if bytes[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if tdouble {
            if i + 2 < bytes.len()
                && bytes[i] == b'"'
                && bytes[i + 1] == b'"'
                && bytes[i + 2] == b'"'
            {
                tdouble = false;
                i += 3;
            } else if bytes[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if single {
            if bytes[i] == b'\\' {
                i += 2;
            } else if bytes[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if bytes[i] == b'\\' {
                i += 2;
            } else if bytes[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'#' {
            break;
        }
        if i + 2 < bytes.len()
            && bytes[i] == b'\''
            && bytes[i + 1] == b'\''
            && bytes[i + 2] == b'\''
        {
            tsingle = true;
            i += 3;
            continue;
        }
        if i + 2 < bytes.len()
            && bytes[i] == b'"'
            && bytes[i + 1] == b'"'
            && bytes[i + 2] == b'"'
        {
            tdouble = true;
            i += 3;
            continue;
        }
        if bytes[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if bytes[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        if bytes[i] == b'(' || bytes[i] == b'[' || bytes[i] == b'{' {
            if bytes[i] == b'(' && depth == 0 && find_matching(s, i) == Some(end) {
                candidate = Some(i);
            }
            depth += 1;
        } else if bytes[i] == b')' || bytes[i] == b']' || bytes[i] == b'}' {
            depth -= 1;
        }
        i += 1;
    }
    candidate.map(|pos| (s[..pos].to_string(), s[pos + 1..end].to_string()))
}

/// Last top-level `.attr` split (`receiver`, `attr`).
fn split_receiver_method(func: &str) -> Option<(String, String)> {
    let b = func.as_bytes();
    let n = b.len();
    let mut depth: i32 = 0;
    let mut i = 0;
    let mut single = false;
    let mut double = false;
    let mut last_dot: Option<usize> = None;
    while i < n {
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'.' if depth == 0 => last_dot = Some(i),
            _ => {}
        }
        i += 1;
    }
    let dot = last_dot?;
    let receiver = func[..dot].trim().to_string();
    let attr = func[dot + 1..].trim().to_string();
    if receiver.is_empty() || !is_identifier(&attr) {
        return None;
    }
    Some((receiver, attr))
}

/// `_named_content` for a plain expression: a `Name`, or an `Attribute`
/// whose attr is content-named and whose base is not a transport `Name`.
fn is_named_content_expr(expr: &str) -> bool {
    let e = expr.trim();
    if is_identifier(e) {
        return is_content_name(e);
    }
    if let Some((base, attr)) = split_receiver_method(e) {
        if !is_content_name(&attr) {
            return false;
        }
        let base_t = base.trim();
        if is_identifier(base_t) && is_transport_base(base_t) {
            return false;
        }
        // `resp.text` is out; `event.text`, `a.b.display_name` print.
        return true;
    }
    false
}

/// `_named_content(Attribute(base, attr))` for the `getattr` shape.
fn named_content_from_parts(base: &str, attr: &str) -> bool {
    if !is_content_name(attr) {
        return false;
    }
    let b = base.trim();
    if is_identifier(b) && is_transport_base(b) {
        return false;
    }
    true
}

/// `_prints_content`: true when evaluating `expr` yields (a piece of) a
/// content-named value as text.
pub fn prints_content(expr: &str) -> bool {
    let mut e = expr.trim();
    if e.is_empty() {
        return false;
    }
    // `*args` (`Starred`): judge the value.
    if let Some(rest) = e.strip_prefix('*') {
        // `**kwargs` still judges the value the same way.
        let rest = rest.trim_start_matches('*').trim();
        if rest.is_empty() {
            return false;
        }
        return prints_content(rest);
    }
    // String literal: only an f-string interpolation can print.
    if is_string_literal(e) {
        if !is_fstring(e) {
            return false;
        }
        let Some(body) = fstring_body(e) else {
            return false;
        };
        for inner in f_interpolations(body) {
            if prints_content(&strip_format_spec(&inner)) {
                return true;
            }
        }
        return false;
    }
    if matches!(e, "None" | "True" | "False" | "...") {
        return false;
    }
    if is_number(e) {
        return false;
    }
    // Parenthesized: judge the inside (`(event.text or '')`).
    while let Some(inner) = strip_one_outer_paren(e) {
        e = inner.trim();
        if e.is_empty() {
            return false;
        }
        if is_string_literal(e) {
            return prints_content(e);
        }
        if matches!(e, "None" | "True" | "False" | "...") {
            return false;
        }
        if is_number(e) {
            return false;
        }
    }
    // `A if C else B`: judge the taken arms, never the condition.
    if let Some((body, orelse)) = split_ifexp(e) {
        return prints_content(&body) || prints_content(&orelse);
    }
    // `a or b` / `a and b`: any arm printing is enough.
    if let Some(parts) = split_boolop(e) {
        return parts.iter().any(|p| prints_content(p));
    }
    // `"..." % (a, b)` and `"a" + text`: judge the sides.
    if let Some((left, right)) = split_binop(e) {
        if prints_content(&left) {
            return true;
        }
        let r = right.trim();
        // `%`-right tuple: `%(a, b)` judges each element.
        if r.starts_with('(') && r.ends_with(')') {
            if let Some(inner) = strip_one_outer_paren(r) {
                let elems = split_top_level(inner, b',');
                if elems.len() > 1 {
                    return elems.iter().any(|el| prints_content(el));
                }
            }
        }
        return prints_content(&right);
    }
    // `X[...]`: judge `X` (`content[:200]` still prints).
    if let Some(base) = subscript_base(e) {
        return prints_content(&base);
    }
    // Calls: string methods and passthroughs still print; everything else
    // (`len`, `bool`, `redact_phone`, `hash_for_log`) hides the value.
    if let Some((func, args_inner)) = parse_outer_call(e) {
        let func_t = func.trim();
        if let Some((receiver, method)) = split_receiver_method(func_t) {
            if STRING_METHODS.contains(&method.as_str()) {
                return prints_content(&receiver);
            }
        }
        let dotted: String = func_t
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if PASSTHROUGH_CALLS.contains(&dotted.as_str()) {
            let args = split_top_level(&args_inner, b',');
            // `str()` with no args prints nothing.
            if args.len() == 1 && args[0].trim().is_empty() {
                return false;
            }
            if args.is_empty() {
                return false;
            }
            return prints_content(args[0].trim());
        }
        if dotted == "getattr" {
            let args = split_top_level(&args_inner, b',');
            if args.len() >= 2 {
                if let Some(attr) = unquote(args[1].trim()) {
                    return named_content_from_parts(args[0].trim(), &attr);
                }
            }
            return false;
        }
        return false;
    }
    is_named_content_expr(e)
}

/// Receiver text immediately before `dot_idx` (identifier/`_`/`‘.’` run).
fn receiver_before(s: &str, dot_idx: usize) -> String {
    let b = s.as_bytes();
    let mut start = dot_idx;
    while start > 0 {
        let c = b[start - 1];
        if c.is_ascii_alphanumeric() || c == b'_' || c == b'.' {
            start -= 1;
        } else {
            break;
        }
    }
    s[start..dot_idx].trim_matches('.').to_string()
}

/// Level method after `dot_idx` (`info`, `warning`, …) plus the index of its
/// opening `(`. Returns `(level, paren_idx)`.
fn level_at(s: &str, dot_idx: usize) -> Option<(String, usize)> {
    let b = s.as_bytes();
    let n = b.len();
    let mut i = dot_idx + 1;
    while i < n && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    let start = i;
    while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        i += 1;
    }
    if start == i {
        return None;
    }
    let level = s[start..i].to_string();
    let mut j = i;
    while j < n && (b[j] == b' ' || b[j] == b'\t') {
        j += 1;
    }
    if j < n && b[j] == b'(' {
        Some((level, j))
    } else {
        None
    }
}

/// All `(start_lineno, args_inner)` log calls in one logical line.
fn log_calls_in_line(line: &str) -> Vec<String> {
    let b = line.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0;
    let mut single = false;
    let mut double = false;
    let mut tsingle = false;
    let mut tdouble = false;
    while i < n {
        if tsingle {
            if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
                tsingle = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if tdouble {
            if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
                tdouble = false;
                i += 3;
            } else if b[i] == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if single {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'\'' {
                single = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if double {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                double = false;
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i] == b'#' {
            break;
        }
        if i + 2 < n && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
            tsingle = true;
            i += 3;
            continue;
        }
        if i + 2 < n && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
            tdouble = true;
            i += 3;
            continue;
        }
        if b[i] == b'\'' {
            single = true;
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            double = true;
            i += 1;
            continue;
        }
        if b[i] == b'.' {
            if let Some((level, paren)) = level_at(line, i) {
                if LEVELS.contains(&level.as_str()) {
                    let receiver = receiver_before(line, i);
                    if receiver.to_ascii_lowercase().contains("log") {
                        if let Some(close) = find_matching(line, paren) {
                            out.push(line[paren + 1..close].to_string());
                            i = close + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// `user_content_in_log`: sorted, de-duplicated 1-based line numbers whose
/// INFO+ log call prints user content (textual port; no AST, no `Ctx`).
pub fn user_content_in_log(src: &str) -> Vec<usize> {
    let mut hits: Vec<usize> = Vec::new();
    for (start, logical) in logical_lines(src) {
        for args_inner in log_calls_in_line(&logical) {
            if args_inner.trim().is_empty() {
                continue;
            }
            let args = split_top_level(&args_inner, b',');
            if args.iter().any(|a| prints_content(a)) {
                hits.push(start);
                break;
            }
        }
    }
    hits.sort_unstable();
    hits.dedup();
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outer_paren_strips_once() {
        assert_eq!(strip_one_outer_paren("(text)"), Some("text"));
        assert!(strip_one_outer_paren("text").is_none());
    }

    #[test]
    fn content_names_match_case_insensitively() {
        assert!(is_content_name("TEXT"));
        assert!(is_content_name("quote_text"));
        assert!(!is_content_name("error_text"));
        assert!(!is_content_name("stderr_text"));
        assert!(!is_content_name("user_id"));
    }
}
