//! Quote-aware newline masking for the approval hardline floor.
//!
//! PARITY: `approval/detection/quoted_newlines.py` @ a6d60ed (38 LOC, ported 1:1).
//!
//! A quoted newline is DATA to the shell, yet the flat command-start class
//! treats every raw `\n` as a command start, so multi-line quoted arguments
//! (commit messages, message bodies) tripped the hardline blocklist when a
//! data line began with e.g. `sudo reboot`. Quote tracking mirrors the
//! upstream shell lexer. Unquoted newlines pass through; an unclosed quote
//! absorbs following newlines exactly as the shell would, so masking them
//! cannot hide a runnable command.
//!
//! A `$(...)` / backtick substitution inside double quotes is EXECUTABLE,
//! not data: its body is re-scanned with a fresh quote state so a newline
//! that separates commands inside it survives as a command boundary.
//!
//! SELF-CONTAINED LEXER: upstream shares `_scan_shell` with
//! `approval/detection/parser_budget.py` (plus `_is_shell_comment_start`
//! from `approval/detection/ansi_c.py`). Neither is ported yet, so this
//! module carries the minimal equivalent: quote/escape tracking, `#`
//! comments, and `$(...)` / backtick spans recognized inside double quotes
//! only (`subst="q"`). Unquoted `$(...)` needs no span here: it is scanned
//! inline and its newlines already pass through.
//!
//! DIVERGENCE (encoding): `mask_quoted_newlines_span` indices count Unicode
//! scalar values, matching Python `str` indexing. Byte offsets would split
//! UTF-8; callers must convert accordingly.

/// Replace raw newlines inside single/double quotes with a space.
///
/// Detection-only: quoted newlines are shell DATA, unquoted newlines still
/// separate commands downstream.
///
/// PARITY: `_mask_quoted_newlines`.
pub fn mask_quoted_newlines(command: &str) -> String {
    if !command.contains('\n') && !command.contains('\r') {
        return command.to_string();
    }
    let chars: Vec<char> = command.chars().collect();
    let end = chars.len();
    mask_span_chars(&chars, 0, end)
}

/// `mask_quoted_newlines` over the char range `command[start:end]`.
///
/// `start`/`end` are char (Unicode scalar) offsets, matching Python slicing;
/// out-of-range bounds clamp, and `start >= end` yields an empty string.
///
/// PARITY: `_mask_quoted_newlines_span`.
pub fn mask_quoted_newlines_span(command: &str, start: usize, end: usize) -> String {
    let chars: Vec<char> = command.chars().collect();
    let len = chars.len();
    let start = start.min(len);
    let end = end.min(len);
    if start >= end {
        return String::new();
    }
    mask_span_chars(&chars, start, end)
}

fn mask_span_chars(chars: &[char], start: usize, end: usize) -> String {
    let mut out = String::new();
    for step in scan_shell(chars, start, end) {
        match step.kind {
            StepKind::Subst => {
                // j is just past the closer; keep opener and closer, recurse into the body.
                let body_start = if starts_dollar_paren_at(chars, step.i) {
                    step.i + 2
                } else {
                    step.i + 1
                };
                let body_end = step.j.saturating_sub(1);
                push_chars(&mut out, chars, step.i, body_start);
                out.push_str(&mask_span_chars(chars, body_start, body_end));
                push_chars(&mut out, chars, body_end, step.j);
            }
            StepKind::Char
                if step.quote.is_some() && (chars[step.i] == '\r' || chars[step.i] == '\n') =>
            {
                // A CR too: PowerShell rules treat it as a break.
                out.push(' ');
            }
            _ => push_chars(&mut out, chars, step.i, step.j),
        }
    }
    out
}

fn push_chars(out: &mut String, chars: &[char], from: usize, to: usize) {
    for &c in &chars[from..to] {
        out.push(c);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepKind {
    Char,
    Esc,
    Quote,
    Subst,
    Comment,
}

#[derive(Debug, Clone, Copy)]
struct Step {
    kind: StepKind,
    i: usize,
    j: usize,
    quote: Option<char>,
}

/// Whether the `#` at `index` starts a comment: it must begin a word.
///
/// PARITY: `_is_shell_comment_start` (`approval/detection/ansi_c.py`).
fn is_shell_comment_start(chars: &[char], index: usize) -> bool {
    if chars[index] != '#' {
        return false;
    }
    if index == 0 {
        return true;
    }
    let prev = chars[index - 1];
    if !(prev.is_whitespace() || matches!(prev, ';' | '&' | '|' | '(' | ')' | '<' | '>')) {
        return false;
    }
    let mut j = index as isize - 2;
    while j >= 0 && chars[j as usize] == '\\' {
        j -= 1;
    }
    (index as isize - 2 - j) % 2 == 0
}

/// The single quote/escape state machine behind the detection scanners.
///
/// Yields `(kind, i, j, quote)` steps over `chars[start:end]`. Substitutions
/// are recognized inside double quotes only (`subst="q"`); comments are
/// skipped without interpreting their quote syntax.
///
/// PARITY: `_scan_shell` (`approval/detection/parser_budget.py`) fixed at
/// `subst="q"`, `comments=True`.
fn scan_shell(chars: &[char], start: usize, end: usize) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut quote: Option<char> = None;
    let mut i = start;
    while i < end {
        let ch = chars[i];
        if quote.is_none() && is_shell_comment_start(chars, i) {
            let mut j = i;
            while j < end && chars[j] != '\n' {
                j += 1;
            }
            steps.push(Step {
                kind: StepKind::Comment,
                i,
                j,
                quote,
            });
            i = j;
            continue;
        }
        if quote != Some('\'') && ch == '\\' && i + 1 < end {
            steps.push(Step {
                kind: StepKind::Esc,
                i,
                j: i + 2,
                quote,
            });
            i += 2;
            continue;
        }
        let is_quote = match quote {
            Some(q) => ch == q,
            None => ch == '\'' || ch == '"',
        };
        if is_quote {
            steps.push(Step {
                kind: StepKind::Quote,
                i,
                j: i + 1,
                quote,
            });
            quote = if quote.is_some() { None } else { Some(ch) };
            i += 1;
            continue;
        }
        if quote == Some('"') && (ch == '`' || starts_dollar_paren_at(chars, i)) {
            let close = if ch == '`' {
                scan_backtick_end(chars, i)
            } else {
                scan_dollar_paren_end(chars, i)
            };
            if let Some(close) = close {
                steps.push(Step {
                    kind: StepKind::Subst,
                    i,
                    j: close,
                    quote,
                });
                i = close;
                continue;
            }
        }
        steps.push(Step {
            kind: StepKind::Char,
            i,
            j: i + 1,
            quote,
        });
        i += 1;
    }
    steps
}

fn starts_dollar_paren_at(chars: &[char], i: usize) -> bool {
    chars.len() >= i + 2 && chars[i] == '$' && chars[i + 1] == '('
}

/// Offset just past the balanced `$(...)` closer, or `None` if unclosed.
///
/// Scans from `start + 2` with plain quote/escape tracking (no nested
/// substitution recognition), counting nested `$(` against `)`.
///
/// PARITY: `_scan_dollar_paren_end` / `_dollar_paren_end`.
fn scan_dollar_paren_end(chars: &[char], start: usize) -> Option<usize> {
    let mut depth: i64 = 1;
    let mut quote: Option<char> = None;
    let mut i = start + 2;
    while i < chars.len() {
        let ch = chars[i];
        // Mirror _scan_shell's esc/quote handling with subst="" (no comments).
        if quote != Some('\'') && ch == '\\' && i + 1 < chars.len() {
            i += 2;
            continue;
        }
        let is_quote = match quote {
            Some(q) => ch == q,
            None => ch == '\'' || ch == '"',
        };
        if is_quote {
            quote = if quote.is_some() { None } else { Some(ch) };
            i += 1;
            continue;
        }
        if quote.is_none() {
            if starts_dollar_paren_at(chars, i) {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
        }
        i += 1;
    }
    None
}

/// Offset just past the backtick closer, or `None` if unclosed.
///
/// Backticks have no quote awareness: only a backslash escapes the next char.
///
/// PARITY: `_scan_backtick_end` / `_backtick_end` (`(?:\\.|[^` + "`" + `\\])*` + "`" + ``, DOTALL).
fn scan_backtick_end(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if chars[i] == '`' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}
