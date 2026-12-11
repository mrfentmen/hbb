//! Quoted grep PCRE operand spans for the approval detectors.
//!
//! PARITY: `approval/detection/grep_spans.py` @ a6d60ed (83 LOC, ported 1:1
//! at the option-grammar level).
//!
//! A quoted PCRE pattern is shell DATA, yet the flat hardline/dangerous
//! patterns match it as code, so `grep -P 'rm -rf /'` tripped the
//! unconditional floor. Callers blank the spans this module reports (see
//! [`grep_safe_detection_variant`]) before running those patterns, and fail
//! closed on `malformed`: an ambiguous or malformed grep parse keeps the
//! original command, hiding nothing on an uncertain parse.
//!
//! SELF-CONTAINED LEXER: upstream shares `_scan_shell` (plus comment,
//! deobfuscation, wrapper and segment helpers) with
//! `approval/detection/patterns.py` and `approval/detection/shell_tokens.py`.
//! None of those are ported yet, so this module carries the minimal
//! equivalents: quote/escape tracking, `#` comments, `$(...)`/backtick/`${}`
//! spans, top-level `;&|`/newline splitting, wrapper peeling (`sudo`, `env`,
//! …), and the span-keeping word lexer. Anything the minimal layer cannot
//! prove is left unmasked (fail closed, may over-block) or reported
//! malformed, never silently hidden.
//!
//! DOCUMENTED DIVERGENCES (all in the safe direction — an unmasked span can
//! over-block, never under-block):
//! - Offsets are byte offsets into `command`; upstream uses Python `str`
//!   (code-point) offsets. Identical for ASCII, which covers all shell
//!   syntax the lexer acts on.
//! - Blank splitting uses ASCII whitespace (plus Unicode via
//!   `char::is_whitespace` in the word lexer); exotic Unicode blanks inside
//!   exotic spellings may tokenize differently. No masking is lost silently:
//!   a disagreement surfaces as no-span or malformed.
//! - `sudo` query-option bundles (`sudo -nl …`, covered upstream by
//!   `wrappers._is_query_option`) are not recognized: the wrapped command is
//!   still scanned. Over-masks only in a contrived spelling.
//! - `env --split-string`/`-S` payloads and `$()`/backtick operand
//!   substitutions inside the grep word itself are not deobfuscated: the
//!   grep is missed and nothing is hidden.
//! - Keyword-led commands without a separator (`then grep …`, `do grep …`)
//!   are recognized one transition deep only when reached through a recorded
//!   command start; anything deeper is left unmasked.
//! - There is no parser-budget charger here; the scan always runs to
//!   completion, exactly as upstream does outside a `parser_budget` context.
//!   Budget enforcement belongs to the future `parser_budget` port.

/// Long grep options that own the following token (`--opt value`).
const LONG_OPTS_WITH_ARG: &[&str] = &[
    "--after-context",
    "--before-context",
    "--binary-files",
    "--context",
    "--directories",
    "--devices",
    "--exclude",
    "--exclude-dir",
    "--exclude-from",
    "--file",
    "--include",
    "--label",
    "--max-count",
    "--regexp",
];
/// Short grep option letters that own the rest of the bundle or the next token.
const SHORT_OPTS_WITH_ARG: &[char] = &['A', 'B', 'C', 'D', 'd', 'e', 'f', 'm'];
/// Shell words peeled as wrappers before the executable name.
const WRAPPERS: &[&str] = &[
    "sudo", "env", "exec", "nohup", "setsid", "time", "command", "builtin", "nice", "timeout",
    "stdbuf", "ionice", "chrt", "taskset", "chroot",
];
/// Shell keywords after which the next word is also a command.
const TRANSITIONS: &[&str] = &[
    "if", "then", "else", "elif", "do", "while", "until", "!", "coproc",
];

/// Structurally locate quoted grep PCRE operands: `(spans, malformed)`.
///
/// Byte offsets into `command`. On an ambiguous or malformed grep parse the
/// result is `(vec![], true)` — callers fail closed and use the original
/// command. A grep with no PCRE flag yields `(vec![], false)`.
///
/// PARITY: `_quoted_grep_pattern_spans`.
pub fn quoted_grep_pattern_spans(command: &str) -> (Vec<(usize, usize)>, bool) {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (seg_start, seg_end) in top_level_segments(command) {
        let segment = &command[seg_start..seg_end];
        for cmd_start in command_starts(segment) {
            let Some((word_start, _, word)) = command_word_at(segment, cmd_start) else {
                continue;
            };
            if basename_lower(&deobfuscate_word(word)) != "grep"
                && basename_lower(&deobfuscate_word(word)) != "egrep"
            {
                continue;
            }
            let Some(tokens) = shell_tokens_with_spans(segment, word_start) else {
                return (Vec::new(), true);
            };
            if tokens.is_empty() {
                continue;
            }
            let args = &tokens[1..];
            let mut pcre = false;
            let mut explicit = false;
            let mut operand: Option<usize> = None;
            let mut pattern_indexes: Vec<usize> = Vec::new();
            let mut i = 0;
            let mut options = true;
            while i < args.len() {
                let token = &args[i].value;
                if options && token == "--" {
                    options = false;
                } else if options && token.starts_with("--") {
                    let (option, equals) = match token.find('=') {
                        Some(eq) => (&token[..eq], true),
                        None => (token.as_str(), false),
                    };
                    pcre = pcre || option == "--perl-regexp";
                    explicit = explicit || option == "--regexp" || option == "--file";
                    let takes_next = LONG_OPTS_WITH_ARG.contains(&option) && !equals;
                    if takes_next && i + 1 >= args.len() {
                        return (Vec::new(), true);
                    }
                    if option == "--regexp" {
                        pattern_indexes.push(if takes_next { i + 1 } else { i });
                    }
                    if takes_next {
                        i += 1;
                    }
                } else if options && token.starts_with('-') && token != "-" {
                    let chars: Vec<char> = token[1..].chars().collect();
                    let mut j = 0;
                    while j < chars.len() {
                        let ch = chars[j];
                        pcre = pcre || ch == 'P';
                        explicit = explicit || ch == 'e' || ch == 'f';
                        if SHORT_OPTS_WITH_ARG.contains(&ch) {
                            // The first argument-taking short option owns the
                            // rest of the bundle, or the next token when last.
                            let attached = j + 1 < chars.len();
                            if !attached && i + 1 >= args.len() {
                                return (Vec::new(), true);
                            }
                            if ch == 'e' {
                                pattern_indexes.push(if attached { i } else { i + 1 });
                            }
                            if !attached {
                                i += 1;
                            }
                            break;
                        }
                        j += 1;
                    }
                } else if operand.is_none() {
                    operand = Some(i);
                }
                i += 1;
            }
            if !explicit {
                match operand {
                    None => return (Vec::new(), pcre),
                    Some(o) => pattern_indexes.push(o),
                }
            }
            if pcre {
                for &pi in &pattern_indexes {
                    let t = &args[pi];
                    if t.quoted {
                        spans.push((seg_start + t.start, seg_start + t.end));
                    }
                }
            }
        }
    }
    (spans, false)
}

/// Blank quoted grep PCRE spans with spaces: `(variant, malformed)`.
///
/// Detection-only rewrite; the mask keeps quoting intact. A malformed (or
/// span-free) command is returned unchanged.
///
/// PARITY: `_grep_safe_detection_variant`.
pub fn grep_safe_detection_variant(command: &str) -> (String, bool) {
    let (spans, malformed) = quoted_grep_pattern_spans(command);
    if malformed || spans.is_empty() {
        return (command.to_string(), malformed);
    }
    (splice(command, &spans), false)
}

/// Apply sorted, non-overlapping `(start, end)` blanking edits in one pass.
///
/// PARITY: `patterns._splice` (text variant: every edit writes spaces).
fn splice(command: &str, spans: &[(usize, usize)]) -> String {
    let mut out = String::with_capacity(command.len());
    let mut previous = 0;
    for &(start, end) in spans {
        out.push_str(&command[previous..start]);
        out.push_str(&" ".repeat(end - start));
        previous = end;
    }
    out.push_str(&command[previous..]);
    out
}

/// One shell word with its source span (byte offsets into the segment).
///
/// `quoted` is the upstream `inert` flag: only a wholly single-quoted
/// operand (or a word containing `='` and ending in `'`) is inert shell
/// data — double quotes still execute `$()` and backticks.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellToken {
    value: String,
    start: usize,
    end: usize,
    quoted: bool,
}

/// Index just past the backtick closing the one opened at `i`, or `None`.
///
/// Naive match of `shell_tokens._backtick_end_from`: a backtick preceded by
/// a single backslash byte is skipped (no escape-parity tracking).
fn backtick_end_from(segment: &str, i: usize) -> Option<usize> {
    let bytes = segment.as_bytes();
    if i >= bytes.len() {
        return None;
    }
    let mut search = i + 1;
    loop {
        let rest = segment.get(search..)?;
        let rel = rest.find('`')?;
        let j = search + rel;
        if j > 0 && bytes[j - 1] == b'\\' {
            search = j + 1;
            continue;
        }
        return Some(j);
    }
}

/// Lex words as value/span/quoted triples, or `None` on malformed quoting.
///
/// Lexing stops at the end of the simple command starting at `start`: an
/// unquoted `;`, `|`, `&`, newline, or the `)`/backtick closing the
/// substitution the command sits inside.
///
/// PARITY: `shell_tokens._shell_tokens_with_spans` (default `_scan_shell`
/// form inlined: one char per step, backslash-plus-next outside single
/// quotes is one `esc` step).
fn shell_tokens_with_spans(segment: &str, start: usize) -> Option<Vec<ShellToken>> {
    if start > segment.len() || !segment.is_char_boundary(start) {
        return None;
    }
    let mut tokens: Vec<ShellToken> = Vec::new();
    let mut value = String::new();
    let mut token_start: Option<usize> = None;
    let mut quote: Option<char> = None;
    let mut depth: usize = 0;
    let mut in_backtick = false;
    let mut end_at = segment.len();

    let flush = |tokens: &mut Vec<ShellToken>, value: &mut String, token_start: usize, end: usize,
                 segment: &str| {
        let raw = &segment[token_start..end];
        let inert = (raw.starts_with('\'') && raw.ends_with('\''))
            || (raw.contains("='") && raw.ends_with('\''));
        tokens.push(ShellToken {
            value: std::mem::take(value),
            start: token_start,
            end,
            quoted: inert,
        });
    };

    let mut i = start;
    while i < segment.len() {
        let ch = segment[i..].chars().next()?;
        let ch_len = ch.len_utf8();
        let has_next = segment[i + ch_len..].chars().next().is_some();
        let is_esc = quote != Some('\'') && ch == '\\' && has_next;
        let is_quote =
            !is_esc && (Some(ch) == quote || (quote.is_none() && (ch == '\'' || ch == '"')));

        if !is_esc && !is_quote && quote.is_none() {
            if ch != '\n' && ch.is_whitespace() {
                if let Some(ts) = token_start {
                    flush(&mut tokens, &mut value, ts, i, segment);
                    token_start = None;
                }
                i += ch_len;
                continue;
            }
            if segment[i..].starts_with("$(") {
                depth += 1;
            } else if ch == '`' {
                if in_backtick {
                    in_backtick = false;
                } else if depth == 0 && backtick_end_from(segment, i).is_none() {
                    end_at = i;
                    break;
                } else {
                    in_backtick = true;
                }
            } else if ch == ')' {
                if depth == 0 {
                    end_at = i;
                    break;
                }
                depth -= 1;
            } else if ch == ';' || ch == '|' || ch == '&' || ch == '\n' {
                end_at = i;
                break;
            }
        }

        if token_start.is_none() {
            token_start = Some(i);
        }
        if is_quote {
            quote = if quote.is_some() { None } else { Some(ch) };
            i += ch_len;
        } else if is_esc {
            let escaped = segment[i + ch_len..].chars().next()?;
            value.push(escaped);
            i += ch_len + escaped.len_utf8();
        } else if ch == '\\' && quote.is_none() {
            return None; // dangling backslash
        } else {
            value.push(ch);
            i += ch_len;
        }
    }
    if quote.is_some() {
        return None;
    }
    if let Some(ts) = token_start {
        flush(&mut tokens, &mut value, ts, end_at, segment);
    }
    Some(tokens)
}

/// Whether the `#` at byte `i` starts a comment: it must begin a word.
///
/// PARITY: `ansi_c._is_shell_comment_start` (backslash parity counts runs
/// of `\\` before the `#`; an escaped separator keeps the `#` literal).
fn is_comment_start(bytes: &[u8], i: usize) -> bool {
    if bytes[i] != b'#' {
        return false;
    }
    if i == 0 {
        return true;
    }
    let prev = bytes[i - 1];
    if !(prev.is_ascii_whitespace() || b";&|()<>".contains(&prev)) {
        return false;
    }
    let mut backslashes = 0;
    let mut j = i as isize - 2;
    while j >= 0 && bytes[j as usize] == b'\\' {
        backslashes += 1;
        j -= 1;
    }
    backslashes % 2 == 0
}

/// Byte ranges of top-level command segments: split at unquoted `;`, `&`,
/// `|`, newlines and comments, tracking quotes, escapes and (naively, like
/// upstream) ignoring substitution nesting.
///
/// PARITY: `patterns._iter_top_level_shell_segments`.
fn top_level_segments(command: &str) -> Vec<(usize, usize)> {
    let bytes = command.as_bytes();
    let n = bytes.len();
    let mut segs = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    while i < n {
        let c = bytes[i];
        if quote != Some(b'\'') && c == b'\\' && i + 1 < n {
            i += 2;
            continue;
        }
        if c == b'\'' || c == b'"' {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(c);
            }
            i += 1;
            continue;
        }
        if quote.is_none() {
            if c == b'#' && is_comment_start(bytes, i) {
                if start < i {
                    segs.push((start, i));
                }
                let mut j = i;
                while j < n && bytes[j] != b'\n' {
                    j += 1;
                }
                start = j;
                i = j;
                continue;
            }
            if c == b';' || c == b'&' || c == b'|' || c == b'\n' {
                if start < i {
                    segs.push((start, i));
                }
                start = i + 1;
            }
        }
        i += 1;
    }
    if start < n {
        segs.push((start, n));
    }
    segs
}

/// Strip quoting/escapes the way the shell reads a command word.
///
/// Two passes (upstream `_deobfuscate_shell_word` iterates to fixpoint);
/// brace-alternation and command-substitution expansion are out of scope
/// (see module docs) and left literal.
fn deobfuscate_word(word: &str) -> String {
    let mut current = word.to_string();
    for _ in 0..2 {
        let previous = current.clone();
        current = strip_word_syntax(&previous);
        if current == previous {
            break;
        }
    }
    current
}

fn strip_word_syntax(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut quote: Option<char> = None;
    let mut chars = word.char_indices().peekable();
    while let Some((_, ch)) = chars.next() {
        if quote != Some('\'') && ch == '\\' {
            if let Some((_, next)) = chars.next() {
                out.push(next);
            } else {
                out.push(ch);
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            if quote == Some(ch) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(ch);
            } else {
                out.push(ch);
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// Lowercased basename after `/` (POSIX `os.path.basename` semantics).
fn basename_lower(word: &str) -> String {
    word.rsplit('/').next().unwrap_or("").to_lowercase()
}

/// `VAR=value` prefix words (matched on the raw word, like upstream).
fn is_env_assignment(word: &str) -> bool {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    for ch in chars {
        if ch == '=' {
            return true;
        }
        if !(ch.is_ascii_alphanumeric() || ch == '_') {
            return false;
        }
    }
    false
}

/// Skip ASCII blanks; always lands on a char boundary.
fn skip_blanks(seg: &str, mut pos: usize) -> usize {
    while let Some(ch) = seg[pos..].chars().next() {
        if ch.is_whitespace() {
            pos += ch.len_utf8();
        } else {
            break;
        }
    }
    pos
}

/// End offset just past a balanced `$(…)` opened at `start`, or `None`.
fn scan_dollar_paren_end(seg: &str, start: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut p = start + 2;
    let mut quote: Option<char> = None;
    while p < seg.len() {
        let ch = seg[p..].chars().next()?;
        let ch_len = ch.len_utf8();
        if quote != Some('\'') && ch == '\\' {
            p += ch_len + seg[p + ch_len..].chars().next().map_or(0, |c| c.len_utf8());
            continue;
        }
        if ch == '\'' || ch == '"' {
            if quote == Some(ch) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(ch);
            }
            p += ch_len;
            continue;
        }
        if quote.is_none() {
            if seg[p..].starts_with("$(") {
                depth += 1;
                p += 2;
                continue;
            }
            if ch == ')' {
                depth -= 1;
                if depth == 0 {
                    return Some(p + ch_len);
                }
            }
        }
        p += ch_len;
    }
    None
}

/// End offset just past the backtick span opened at `start`, or `None`.
///
/// Full escape semantics (`\\.` skipped), matching
/// `parser_budget._scan_backtick_end`.
fn scan_backtick_end(seg: &str, start: usize) -> Option<usize> {
    let mut p = start + 1;
    while p < seg.len() {
        let ch = seg[p..].chars().next()?;
        let ch_len = ch.len_utf8();
        if ch == '\\' {
            p += ch_len + seg[p + ch_len..].chars().next().map_or(0, |c| c.len_utf8());
            continue;
        }
        if ch == '`' {
            return Some(p + ch_len);
        }
        p += ch_len;
    }
    None
}

/// Read one shell word: `(start, end, raw)`; empty when none follows.
///
/// Consumes balanced `$(…)`/backtick/`${…}` spans as word parts and stops
/// at unquoted blanks or `;&|<>()`, mirroring
/// `patterns._read_shell_word` (subst `uq`, brace) for the shapes the grep
/// scan meets.
fn read_shell_word(seg: &str, pos: usize) -> (usize, usize, &str) {
    let start = skip_blanks(seg, pos);
    let mut p = start;
    let mut quote: Option<char> = None;
    while p < seg.len() {
        let ch = seg[p..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        if quote != Some('\'') && ch == '\\' {
            match seg[p + ch_len..].chars().next() {
                Some(next) => p += ch_len + next.len_utf8(),
                None => p += ch_len,
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            if quote == Some(ch) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(ch);
            }
            p += ch_len;
            continue;
        }
        if quote.is_none() {
            if ch == '$' && seg[p..].starts_with("$(") {
                match scan_dollar_paren_end(seg, p) {
                    Some(end) => p = end,
                    None => p += ch_len,
                }
                continue;
            }
            if ch == '`' {
                match scan_backtick_end(seg, p) {
                    Some(end) => p = end,
                    None => p += ch_len,
                }
                continue;
            }
            if ch == '$' && seg[p..].starts_with("${") {
                match seg[p + 2..].find('}') {
                    Some(rel) => p = p + 2 + rel + 1,
                    None => p += ch_len,
                }
                continue;
            }
            if ch.is_whitespace() || ";|&<>()".contains(ch) {
                break;
            }
        }
        p += ch_len;
    }
    (start, p, &seg[start..p])
}

/// Match a shell redirect operator at `pos`: end of the operator itself.
///
/// PARITY: `patterns._SHELL_REDIRECTION_RE` (`[0-9]*` + operator).
fn match_redirect(seg: &str, pos: usize) -> Option<usize> {
    let bytes = seg.as_bytes();
    let n = bytes.len();
    let mut p = pos;
    while p < n && bytes[p].is_ascii_digit() {
        p += 1;
    }
    for op in ["<<", ">>", "<>", ">&", "<&", ">|", "<", ">"] {
        if seg[p..].starts_with(op) {
            return Some(p + op.len());
        }
    }
    None
}

/// Offsets that may begin a command inside `segment`.
///
/// Records the segment start plus every offset after an unquoted command
/// separator or group/substitution opener, mirroring the positions
/// `patterns._iter_shell_command_starts` produces for the shapes the grep
/// scan meets (brace-group `{` opener included).
fn command_starts(segment: &str) -> Vec<usize> {
    let bytes = segment.as_bytes();
    let n = bytes.len();
    let mut starts = vec![0];
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    while i < n {
        let c = bytes[i];
        if quote != Some(b'\'') && c == b'\\' && i + 1 < n {
            i += 2;
            continue;
        }
        if c == b'\'' || c == b'"' {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(c);
            }
            i += 1;
            continue;
        }
        if quote.is_none() {
            if c == b'$' && i + 1 < n && bytes[i + 1] == b'(' {
                starts.push(i + 2);
            } else if c == b'`' {
                starts.push(i + 1);
            } else if c == b';' || c == b'\n' || c == b'&' || c == b'|' || c == b'(' {
                starts.push(i + 1);
            } else if c == b'{' && (i == 0 || bytes[i - 1].is_ascii_whitespace() || b"(;&|".contains(&bytes[i - 1])) {
                starts.push(i + 1);
            }
        }
        i += 1;
    }
    // One entry per blank-skipped position; blank-line runs collapse.
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for s in starts {
        let p = skip_blanks(segment, s.min(n));
        if p < n && seen.insert(p) {
            out.push(p);
        }
    }
    out
}

/// The executable word for the command at `pos`, peeling wrappers.
///
/// Skips redirects (plus the word they own), `VAR=` prefixes, wrapper
/// programs with their options (options with arguments consume the next
/// word; `--` ends option parsing), wrapper positionals (`chroot`,
/// `timeout`, …) and transition keywords. Returns the raw word span, or
/// `None` when no executable follows (e.g. a query-only `sudo -l`).
///
/// PARITY: the peeling half of `patterns._iter_shell_command_word_spans`
/// (query-option nuance in `wrappers._is_query_option` excepted; see docs).
fn command_word_at(segment: &str, pos: usize) -> Option<(usize, usize, &str)> {
    let mut p = pos;
    for _ in 0..8 {
        let (s, e, w) = read_shell_word(segment, p);
        if s == e {
            return None;
        }
        if TRANSITIONS.contains(&deobfuscate_word(w).to_lowercase().as_str()) {
            p = e;
        } else {
            break;
        }
    }
    let mut wrapper: Option<String> = None;
    let mut options = true;
    let mut positionals: u32 = 0;
    for _ in 0..32 {
        let q = skip_blanks(segment, p);
        if let Some(rend) = match_redirect(segment, q) {
            let (_, e2, _) = read_shell_word(segment, rend);
            if e2 == rend {
                return None; // operator with no operand: no command follows
            }
            p = e2;
            continue;
        }
        let (s, e, w) = read_shell_word(segment, p);
        if s == e {
            return None;
        }
        p = e;
        if positionals > 0 {
            positionals -= 1;
            continue;
        }
        if is_env_assignment(w) {
            continue;
        }
        let deob = deobfuscate_word(w);
        let name = basename_lower(&deob);
        if wrapper.is_none() {
            if WRAPPERS.contains(&name.as_str()) {
                positionals = match name.as_str() {
                    "chroot" | "chrt" | "taskset" => 1,
                    "timeout" => 1,
                    _ => 0,
                };
                wrapper = Some(name);
                continue;
            }
            return Some((s, e, w));
        }
        let wname = wrapper.as_deref().unwrap_or("");
        if options && deob == "--" {
            options = false;
            continue;
        }
        if options && deob.starts_with('-') && deob != "-" {
            let opt = deob.split('=').next().unwrap_or("");
            if non_executing_option(wname, opt) {
                return None;
            }
            if wname == "command"
                && !opt.starts_with("--")
                && opt[1..].chars().any(|c| c == 'v' || c == 'V')
            {
                return None;
            }
            if wname == "env" && (opt == "--split-string" || deob.starts_with("-S")) {
                return None;
            }
            if option_takes_arg(wname, opt) && !deob.contains('=') {
                let (_, e2, _) = read_shell_word(segment, p);
                p = e2;
            }
            continue;
        }
        return Some((s, e, w));
    }
    None
}

/// Wrapper options that take no command (`sudo -l`, `command -v`, …).
fn non_executing_option(wrapper: &str, option: &str) -> bool {
    match wrapper {
        "command" => option == "-v" || option == "-V",
        "chrt" => option == "-p" || option == "--pid",
        "ionice" => matches!(option, "-p" | "--pid" | "--pgid" | "--uid"),
        "taskset" => option == "-p" || option == "--pid",
        "sudo" => matches!(
            option,
            "-l" | "--list" | "-v" | "--validate" | "-K" | "--remove-timestamp"
        ),
        _ => false,
    }
}

/// Wrapper options that consume the following token.
fn option_takes_arg(wrapper: &str, option: &str) -> bool {
    match wrapper {
        "chroot" => matches!(option, "--groups" | "--userspec"),
        "sudo" => matches!(
            option,
            "-c" | "--close-from"
                | "-g"
                | "--group"
                | "-h"
                | "--host"
                | "-p"
                | "--prompt"
                | "-u"
                | "--user"
        ),
        "env" => matches!(
            option,
            "-a" | "--argv0" | "-C" | "--chdir" | "-S" | "--split-string" | "-u" | "--unset"
        ),
        "exec" => option == "-a",
        "nice" => matches!(option, "-n" | "--adjustment"),
        "time" => matches!(option, "-f" | "--format" | "-o" | "--output"),
        "timeout" => matches!(option, "-k" | "--kill-after" | "-s" | "--signal"),
        "stdbuf" => matches!(option, "-e" | "--error" | "-i" | "--input" | "-o" | "--output"),
        "ionice" => matches!(option, "-c" | "--class" | "-n" | "--classdata"),
        _ => false,
    }
}
