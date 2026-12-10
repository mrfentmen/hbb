//! Conservative heredoc masking for shell-command scanners.
//!
//! PARITY: approval/detection/shell_heredoc.py @ a6d60ed (332 LOC).
//!
//! A heredoc body is masked ONLY when every delimiter is quoted, every heredoc
//! has an exact terminator line, the simple command owning the heredoc (after
//! env assignments, bare `env` and value-only wrappers like `timeout 600`) is
//! an allowlisted non-shell interpreter, nothing but pipes follows the heredoc
//! on its line, and every command those pipes feed is a known text filter
//! named bare (`| grep`, never `| bash` or `| ./grep`). Any `;`/`&&`/`||`/`&`
//! after the heredoc keeps it visible, since a later command may run what the
//! first one wrote (`cat > f; bash "$f"`). Otherwise the body is left
//! untouched: a false positive is acceptable, hiding shell syntax from a guard
//! is not. Masked bodies keep their newline count (`strip_...`); the scan copy
//! (`mask_...`) drops body lines but keeps the terminator line so an opener is
//! never left without one.
//!
//! `python`/`osascript` bodies are code, not data (`os.system`/`do shell
//! script` reach a shell at runtime), so they are masked for UX-grade scanners
//! only: pass `false` for the code-consumer flag when scanning for forbidden
//! substrings.
//!
//! Divergences (behavior-preserving on shell syntax):
//! - Upstream `(?=\s|$)` lookaheads are `(?:\s|$)` here; only the boolean
//!   `is_match` is used and the sliced owner/pipe segments never end mid-line,
//!   so the verdict is identical.
//! - Scanning is byte-indexed with UTF-8-boundary-safe advances; delimiter and
//!   whitespace classification uses `char::is_whitespace` (identical to
//!   Python `str.isspace` on ASCII shell syntax).
//! - `iter_heredoc_bodies` returns `Vec<(String, String)>` instead of yielding.

use once_cell::sync::Lazy;
use regex::Regex;

// Wrappers that run their argument tail and take only numeric/flag operands,
// so no option can smuggle in a command string (`timeout 600 python3` still
// hands the heredoc to python3).
const VALUE_ONLY_WRAPPERS: &str = r"(?:(?:[A-Za-z0-9_./-]+/)?(?:timeout(?:\s+(?:-[sk]\s*[\w.]+|--(?:signal|kill-after)=[\w.]+|--?[a-z][-a-z]*))*\s+\d+(?:\.\d+)?[smhd]?|nice(?:\s+-n\s*-?\d+|\s+-\d+)?|nohup|stdbuf(?:\s+-[ioe]\s*[0-9LKMG]+)*|ionice(?:\s+-[cn]\s*\d+)*)\s+)*";

fn consumer_pattern(names: &str) -> String {
    format!(
        r"(?i)^\s*(?:[A-Z_][A-Z0-9_]*=\S+\s+)*(?:env\s+)?{}(?:[A-Za-z0-9_./-]+/)?(?:{})(?:\s|$)",
        VALUE_ONLY_WRAPPERS, names
    )
}

static INERT_CONSUMER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&consumer_pattern(r"python(?:3(?:\.\d+)*)?|osascript|cat"))
        .expect("inert heredoc consumer re")
});
static STRICT_INERT_CONSUMER_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(&consumer_pattern("cat")).expect("strict heredoc consumer re"));
// Commands a heredoc owner's stdout may be piped into without the body
// reaching a shell. Bare names only: a path-qualified `./grep` is whatever
// that file is.
static PIPE_FILTER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\s*(?:grep|egrep|fgrep|head|tail|uniq|wc|cut|tr|column|jq|cat)(?:\s|$)")
        .expect("heredoc pipe filter re")
});

fn inert_consumer_re() -> &'static Regex {
    &INERT_CONSUMER_RE
}

fn strict_inert_consumer_re() -> &'static Regex {
    &STRICT_INERT_CONSUMER_RE
}

fn data_consumer_re() -> &'static Regex {
    &STRICT_INERT_CONSUMER_RE
}

fn pipe_filter_re() -> &'static Regex {
    &PIPE_FILTER_RE
}

/// Decode the char starting at byte `idx` (`idx` is always a char boundary).
fn char_at(s: &str, idx: usize) -> char {
    s[idx..].chars().next().expect("char boundary")
}

/// Index just past the backslash-aware span opened at `cursor`.
fn span_end(command: &str, cursor: usize, closer: u8) -> usize {
    let bytes = command.as_bytes();
    let mut end = cursor + 1;
    while end < bytes.len() {
        if bytes[end] == closer {
            return end + 1;
        }
        if bytes[end] == b'\\' && end + 1 < bytes.len() {
            end += 1 + char_at(command, end + 1).len_utf8();
        } else {
            end += 1;
        }
    }
    end
}

/// Blank inert quoted spans; keep `$()`/backtick-bearing ones visible.
fn mask_simple_quotes(command: &str) -> String {
    let bytes = command.as_bytes();
    let mut result = String::with_capacity(command.len());
    let mut cursor = 0;
    while cursor < bytes.len() {
        let c = char_at(command, cursor);
        if c == '\'' || c == '"' {
            let end = if c == '\'' {
                match bytes[cursor + 1..].iter().position(|&b| b == b'\'') {
                    Some(pos) => cursor + 1 + pos + 1,
                    None => {
                        result.push_str(&command[cursor..]);
                        break;
                    }
                }
            } else {
                span_end(command, cursor, b'"')
            };
            let end = end.min(command.len());
            let segment = &command[cursor..end];
            if !segment.ends_with(c) {
                result.push_str(&command[cursor..]);
                break;
            }
            let keep = c == '"' && (segment.contains("$(") || segment.contains('`'));
            if keep {
                result.push_str(segment);
            } else {
                result.push(c);
                result.push(c);
            }
            cursor = end;
        } else if c == '`' {
            let end = span_end(command, cursor, b'`').min(command.len());
            result.push_str(&command[cursor..end]);
            cursor = end;
        } else {
            result.push(c);
            cursor += c.len_utf8();
        }
    }
    result
}

#[derive(Debug, Clone)]
struct HeredocSpec {
    delimiter: String,
    strip_tabs: bool,
    quoted: bool,
    opener_index: usize,
}

/// Parse one `<<` opener -> `(end_index, delimiter, strip_tabs, quoted)`.
fn parse_heredoc_operator(command: &str, index: usize) -> Option<(usize, String, bool, bool)> {
    let bytes = command.as_bytes();
    if !command[index..].starts_with("<<") || command[index..].starts_with("<<<") {
        return None;
    }
    let strip_tabs = command[index + 2..].starts_with('-');
    let mut cursor = if strip_tabs { index + 3 } else { index + 2 };
    while cursor < bytes.len() && (bytes[cursor] == b' ' || bytes[cursor] == b'\t') {
        cursor += 1;
    }
    if cursor >= bytes.len() || bytes[cursor] == b'\r' || bytes[cursor] == b'\n' {
        return None;
    }
    let mut delimiter = String::new();
    let mut quoted = false;
    while cursor < bytes.len() {
        let c = char_at(command, cursor);
        if c.is_whitespace() || matches!(c, ';' | '&' | '|' | '<' | '>' | '(' | ')') {
            break;
        }
        if c == '$' {
            // `$'E'` / `$"E"`: the shell ends at `E`, not `$E` — mask nothing.
            return None;
        }
        if c == '\\' {
            // Backslash-escaped char: quoted, literal.
            if cursor + 1 >= bytes.len() || bytes[cursor + 1] == b'\r' || bytes[cursor + 1] == b'\n' {
                return None;
            }
            quoted = true;
            let next = char_at(command, cursor + 1);
            delimiter.push(next);
            cursor += 1 + next.len_utf8();
        } else if c == '\'' || c == '"' {
            let quote = c;
            quoted = true;
            cursor += 1;
            loop {
                if cursor >= bytes.len() {
                    return None;
                }
                let current = char_at(command, cursor);
                if current == '\r' || current == '\n' {
                    return None;
                }
                if current == quote {
                    break;
                }
                if quote == '"' && current == '\\' {
                    if cursor + 1 >= bytes.len() {
                        return None;
                    }
                    let next = char_at(command, cursor + 1);
                    if matches!(next, '$' | '`' | '"' | '\\' | '\n') {
                        cursor += 1;
                        let escaped = char_at(command, cursor);
                        delimiter.push(escaped);
                        cursor += escaped.len_utf8();
                        continue;
                    }
                    // Else the backslash is literal in double quotes.
                }
                delimiter.push(current);
                cursor += current.len_utf8();
            }
            cursor += 1;
        } else {
            delimiter.push(c);
            cursor += c.len_utf8();
        }
    }
    if delimiter.is_empty() && !quoted {
        return None;
    }
    Some((cursor, delimiter, strip_tabs, quoted))
}

/// Whether `&` at `index` belongs to `>&`/`<&`/`&>` redirection.
fn is_fd_redirect_ampersand(bytes: &[u8], index: usize) -> bool {
    let before = if index > 0 { bytes[index - 1] } else { 0 };
    let after = if index + 1 < bytes.len() {
        bytes[index + 1]
    } else {
        0
    };
    before == b'<' || before == b'>' || after == b'>'
}

/// Scan one logical command.
///
/// Returns `(end, specs, unknown_operator, operators, owner_start)`: each
/// spec is the parsed heredoc; `operators` lists every unquoted operator so a
/// caller can find the simple command owning each heredoc and the pipeline
/// its output feeds; `owner_start` is where the simple command owning the
/// FIRST heredoc begins.
fn scan_heredoc_command_unit(
    command: &str,
    start: usize,
) -> (
    usize,
    Vec<HeredocSpec>,
    bool,
    Vec<(usize, &'static str)>,
    usize,
) {
    let bytes = command.as_bytes();
    let mut cursor = start;
    let mut quote: Option<char> = None;
    let mut comment = false;
    let mut specs: Vec<HeredocSpec> = Vec::new();
    let mut unknown_operator = false;
    let mut operators: Vec<(usize, &'static str)> = Vec::new();
    let mut owner_start = start;
    while cursor < bytes.len() {
        let c = char_at(command, cursor);
        if c == '\n' && (comment || quote.is_none()) {
            break;
        }
        // Backslash escapes (incl. line continuations) outside single quotes
        // skip the next char.
        let escaped = c == '\\' && quote != Some('\'') && !comment && cursor + 1 < bytes.len();
        if comment || quote.is_some() || escaped {
            if Some(c) == quote {
                quote = None;
            }
            if escaped {
                cursor += 1 + char_at(command, cursor + 1).len_utf8();
            } else {
                cursor += c.len_utf8();
            }
        } else if c == '\'' || c == '"' || c == '`' {
            quote = Some(c);
            cursor += 1;
        } else if c == '#'
            && (cursor == start
                || command[..cursor]
                    .chars()
                    .next_back()
                    .map(|p| p.is_whitespace() || matches!(p, ';' | '&' | '|' | '(' | ')'))
                    .unwrap_or(false))
        {
            comment = true;
            cursor += 1;
        } else if command[cursor..].starts_with("<<<") {
            cursor += 3;
        } else if command[cursor..].starts_with("<<") {
            match parse_heredoc_operator(command, cursor) {
                None => {
                    unknown_operator = true;
                    cursor += 2;
                }
                Some((end, delimiter, strip_tabs, quoted)) => {
                    specs.push(HeredocSpec {
                        delimiter,
                        strip_tabs,
                        quoted,
                        opener_index: cursor,
                    });
                    cursor = end;
                }
            }
        } else if (c == ';' || c == '|' || c == '&')
            && !(c == '&' && is_fd_redirect_ampersand(bytes, cursor))
        {
            let rest = &command[cursor..];
            let operator = if rest.starts_with("||") {
                "||"
            } else if rest.starts_with("|&") {
                "|&"
            } else if rest.starts_with("&&") {
                "&&"
            } else if c == ';' {
                ";"
            } else if c == '|' {
                "|"
            } else {
                "&"
            };
            operators.push((cursor, operator));
            cursor += operator.len();
            if specs.is_empty() {
                owner_start = cursor;
            }
        } else {
            cursor += c.len_utf8();
        }
    }
    (cursor, specs, unknown_operator, operators, owner_start)
}

/// Whether the simple command owning the line's first heredoc is an
/// allowlisted consumer and everything after it on the line is `|`-piped
/// text filters.
fn heredoc_feeds_only_inert_owner(
    command: &str,
    start: usize,
    end: usize,
    first_opener: usize,
    operators: &[(usize, &'static str)],
    consumer_re: &Regex,
) -> bool {
    let before: Vec<usize> = operators
        .iter()
        .filter(|(i, _)| *i < first_opener)
        .map(|(i, op)| i + op.len())
        .collect();
    let after: Vec<(usize, &str)> = operators
        .iter()
        .filter(|(i, _)| *i > first_opener)
        .map(|(i, op)| (*i, *op))
        .collect();
    if after.iter().any(|(_, op)| *op != "|" && *op != "|&") {
        return false;
    }
    let mut bounds: Vec<usize> = after.iter().map(|(i, _)| *i).collect();
    bounds.push(end);
    let owner_slice = &command[*before.last().unwrap_or(&start)..bounds[0]];
    if !consumer_re.is_match(&mask_simple_quotes(owner_slice)) {
        return false;
    }
    after
        .iter()
        .enumerate()
        .all(|(k, (i, op))| {
            let segment = &command[i + op.len()..bounds[k + 1]];
            pipe_filter_re().is_match(&mask_simple_quotes(segment))
        })
}

/// The position just past an exact shell heredoc terminator line.
fn find_heredoc_close(
    command: &str,
    body_start: usize,
    delimiter: &str,
    strip_tabs: bool,
) -> Option<usize> {
    if body_start > command.len() {
        return None;
    }
    let mut cursor = body_start;
    loop {
        let after = match command[cursor..].find('\n') {
            Some(pos) => cursor + pos + 1,
            None => command.len(),
        };
        let mut line = &command[cursor..after];
        line = line.strip_suffix('\n').unwrap_or(line);
        line = line.strip_suffix('\r').unwrap_or(line);
        let candidate = if strip_tabs {
            line.trim_start_matches('\t')
        } else {
            line
        };
        if candidate == delimiter {
            return Some(after);
        }
        if after == command.len() && command[cursor..].find('\n').is_none() {
            return None;
        }
        cursor = after;
    }
}

/// End offset of the body part of `[start, end)`, i.e. where its terminator
/// line begins (never before `start`, never splitting a char).
fn body_end_before_terminator(command: &str, start: usize, end: usize) -> usize {
    if end <= start {
        return start;
    }
    let bytes = command.as_bytes();
    let search_end = if bytes[end - 1] == b'\n' {
        end - 1
    } else {
        end
    };
    if search_end <= start {
        return start;
    }
    command[start..search_end]
        .rfind('\n')
        .map(|pos| start + pos + 1)
        .unwrap_or(start)
}

/// `(command_unit, body)` per command line that opens heredocs, quoted or
/// not.
///
/// `command_unit` is the opener line from its owning simple command onward
/// (so its redirects are visible); `body` joins that line's heredoc bodies
/// without terminator lines. Stops at the first unparsable or unterminated
/// heredoc: callers use this to scan MORE text, never less.
pub fn iter_heredoc_bodies(command: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if !command.contains("<<") {
        return out;
    }
    let mut command_start = 0;
    while command_start < command.len() {
        let (command_end, specs, unknown_operator, _post, owner_start) =
            scan_heredoc_command_unit(command, command_start);
        if unknown_operator {
            return out;
        }
        if specs.is_empty() {
            command_start = command_end + 1;
            continue;
        }
        let mut body_cursor = command_end + 1;
        let mut bodies = String::new();
        let mut unterminated = false;
        for spec in &specs {
            match find_heredoc_close(command, body_cursor, &spec.delimiter, spec.strip_tabs) {
                None => {
                    unterminated = true;
                    break;
                }
                Some(close_end) => {
                    let body_end = body_end_before_terminator(command, body_cursor, close_end);
                    bodies.push_str(&command[body_cursor..body_end]);
                    body_cursor = close_end;
                }
            }
        }
        if unterminated {
            return out;
        }
        out.push((
            command[owner_start..command_end].to_string(),
            bodies,
        ));
        command_start = body_cursor;
    }
    out
}

/// `(start, end)` of every provably inert body incl. its terminator line;
/// empty when any `<<` is unknown or unterminated, so nothing is masked.
fn inert_heredoc_body_ranges(command: &str, consumer_re: &Regex) -> Vec<(usize, usize)> {
    // Runs on every terminal call: skip the state machine when no '<<'
    // exists; stop past the last one.
    if !command.contains("<<") {
        return Vec::new();
    }
    let last_opener_index = command.rfind("<<").expect("heredoc opener");
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut command_start = 0;
    while command_start <= last_opener_index {
        let (command_end, specs, unknown_operator, operators, _owner_start) =
            scan_heredoc_command_unit(command, command_start);
        if unknown_operator {
            return Vec::new();
        }
        if specs.is_empty() {
            if command_end >= command.len() {
                break;
            }
            command_start = command_end + 1;
            continue;
        }
        if command_end >= command.len() {
            // Opener with no body line: unterminated — leave visible.
            return Vec::new();
        }
        let mut body_cursor = command_end + 1;
        let mut body_ranges: Vec<(usize, usize, usize)> = Vec::new();
        let mut unterminated = false;
        for spec in &specs {
            match find_heredoc_close(command, body_cursor, &spec.delimiter, spec.strip_tabs) {
                None => {
                    unterminated = true;
                    break;
                }
                Some(close_end) => {
                    body_ranges.push((body_cursor, close_end, spec.opener_index));
                    body_cursor = close_end;
                }
            }
        }
        if unterminated {
            return Vec::new();
        }
        let masked_opener = mask_simple_quotes(&command[command_start..command_end]);
        if specs.iter().all(|spec| spec.quoted)
            && !["$(", "`", "<(", ">(", "(", ")", "{", "}"}
                .iter()
                .any(|marker| masked_opener.contains(marker))
            && heredoc_feeds_only_inert_owner(
                command,
                command_start,
                command_end,
                specs[0].opener_index,
                &operators,
                consumer_re,
            )
        {
            ranges.extend(
                body_ranges
                    .iter()
                    .map(|(start, end, _)| (*start, *end)),
            );
        }
        command_start = body_cursor;
    }
    ranges
}

fn replace_ranges(command: &str, ranges: &[(usize, usize)], keep_newlines: bool) -> String {
    // Single-pass rebuild (ranges are sorted and non-overlapping).
    let mut parts = String::with_capacity(command.len());
    let mut previous = 0;
    for (start, end) in ranges {
        parts.push_str(&command[previous..*start]);
        if keep_newlines {
            parts.push_str(&"\n".repeat(command[*start..*end].matches('\n').count()));
        }
        previous = *end;
    }
    parts.push_str(&command[previous..]);
    parts
}

/// Mask heredoc bodies that are provably inert data (see module docs).
///
/// `mask_code_consumers == false` also leaves bodies owned by code-bearing
/// interpreters (`python`, `osascript`) visible: their payload executes at
/// runtime, so a scanner that looks for forbidden substrings must not have
/// them blanked.
pub fn strip_inert_heredoc_bodies(command: &str, mask_code_consumers: bool) -> String {
    let consumer_re = if mask_code_consumers {
        inert_consumer_re()
    } else {
        strict_inert_consumer_re()
    };
    let ranges = inert_heredoc_body_ranges(command, consumer_re);
    replace_ranges(command, &ranges, true)
}

/// Drop provably inert heredoc bodies and their terminator lines for the
/// approval scanners (same rule as [`strip_inert_heredoc_bodies`]).
/// `code_consumers == false` drops only bodies a data consumer (`cat`) writes
/// out, which may replace the raw command; `true` also drops python/osascript
/// bodies, which are code, so that copy may only be scanned IN ADDITION TO the
/// raw one. Removed, not blanked: long whitespace runs make `\s*`
/// command-position prefixes backtrack quadratically.
pub fn mask_heredoc_bodies_for_shell_scan(command: &str, code_consumers: bool) -> String {
    let consumer_re = if code_consumers {
        inert_consumer_re()
    } else {
        data_consumer_re()
    };
    // The terminator line stays: an opener left without it pairs with a later
    // heredoc's terminator and hides the commands in between from the
    // command-start scan.
    let bodies: Vec<(usize, usize)> = inert_heredoc_body_ranges(command, consumer_re)
        .into_iter()
        .map(|(start, end)| {
            (
                start,
                body_end_before_terminator(command, start, end).max(start),
            )
        })
        .collect();
    replace_ranges(command, &bodies, false)
}
