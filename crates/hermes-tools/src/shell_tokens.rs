//! Span-keeping shell word lexer, ported from
//! `approval/detection/shell_tokens.py` @ a6d60ed (82 LOC).
//!
//! Upstream exists for the approval detector's quoted-grep-operand handling:
//! it lexes the simple command starting at `start` into
//! `(value, start, end, quoted)` words, keeping source spans (which `shlex`
//! does not expose) so the caller can tell which quoted grep operand is data.
//! Lexing stops at the end of that simple command: an unquoted `;`, `|`, `&`
//! or newline, or the `)` / backtick closing the substitution the command
//! sits inside. Without that bound, a grep nested as
//! `"$(grep … | cut …)"` lexed together with the enclosing command's closing
//! quote, read as unbalanced quoting, and reported a hardline block
//! (546 false positives in one run;
//! `sed -n "$(grep -n X f | cut -d: -f1),+3p" f` is the canonical shape).
//!
//! PARITY NOTES:
//! - `_scan_shell` (from `approval/detection/parser_budget.py`) is inlined
//!   here in its default-argument form: no `subst`/`brace` spans, no comments.
//!   Each step is one char, except backslash-plus-next-char outside single
//!   quotes, which is one `esc` step; quote toggling matches upstream exactly.
//! - Upstream indices are Python `str` (code-point) offsets; Rust reports byte
//!   offsets into `segment`. The two are identical for ASCII, which covers
//!   every upstream test and all shell syntax the lexer acts on.
//! - Upstream `_scan_shell` charges the active parser budget per lexed char
//!   and can raise `ParserBudgetExceeded`. There is no global budget in this
//!   crate, so this lexer always runs the linear scan to completion, exactly
//!   as upstream does outside a `parser_budget` context. Budget enforcement
//!   belongs to the future `parser_budget` port, not this module.
//! - `start` must be a char boundary at or below `segment.len()`; a boundary
//!   violation returns `None` (malformed) since no upstream offset can name it.

/// One shell word with its source span.
///
/// `start`/`end` are byte offsets into the scanned `segment`; `end` is the
/// offset of the whitespace/terminator that ended the word (or `segment.len()`
/// at the end of input). `value` strips quote characters and resolves
/// backslash escapes, mirroring `"".join(value)` upstream. `quoted` is the
/// upstream `inert` flag: only a wholly single-quoted operand (or a word
/// containing `='` and ending in `'`) is inert shell data — double quotes
/// still execute `$()` and backticks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellToken {
    pub value: String,
    pub start: usize,
    pub end: usize,
    pub quoted: bool,
}

/// Index of the backtick closing the one opened at byte offset `i`, or `None`
/// when none follows.
///
/// A backtick preceded by a single backslash is skipped, verbatim matching
/// upstream (which checks only `segment[j - 1] == "\\"`, not escape parity).
/// The search starts after `i` whether or not `segment[i]` is itself a
/// backtick, exactly like `segment.find("`", i + 1)` upstream.
pub fn backtick_end_from(segment: &str, i: usize) -> Option<usize> {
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

/// Lex shell words as `(value, start, end, quoted)` spans, or `None` on
/// malformed quoting.
///
/// Deliberately small lexer that never expands shell syntax. `start` is the
/// byte offset the simple command begins at. Returns `None` when quotes are
/// left unbalanced or a dangling backslash ends the input outside single
/// quotes — callers fail closed on `None`.
pub fn shell_tokens_with_spans(segment: &str, start: usize) -> Option<Vec<ShellToken>> {
    if start > segment.len() || !segment.is_char_boundary(start) {
        return None;
    }
    let mut tokens: Vec<ShellToken> = Vec::new();
    let mut value = String::new();
    let mut token_start: Option<usize> = None;
    let mut quote: Option<char> = None;
    let mut depth: usize = 0;
    // A backtick opened AFTER start is an operand substitution
    // (``grep -e `cmd` f``); its closer belongs to it, not to an enclosing
    // backtick the command might sit inside.
    let mut in_backtick = false;
    let mut end_at = segment.len();

    let flush = |tokens: &mut Vec<ShellToken>, value: &mut String, token_start: usize, end: usize| {
        let raw = &segment[token_start..end];
        // Only a wholly single-quoted operand is inert shell data. Double
        // quotes still execute $() and backticks; unquoted substitutions do too.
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
        // `esc`: backslash plus the char it escapes; never inside single quotes.
        let is_esc = quote != Some('\'') && ch == '\\' && has_next;
        // `quote`: an opening/closing quote char.
        let is_quote =
            !is_esc && (Some(ch) == quote || (quote.is_none() && (ch == '\'' || ch == '"')));

        if !is_esc && !is_quote && quote.is_none() {
            if ch.is_whitespace() && ch != '\n' {
                if let Some(ts) = token_start {
                    flush(&mut tokens, &mut value, ts, i);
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
                    end_at = i; // unmatched: it closes the substitution this command sits inside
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
        flush(&mut tokens, &mut value, ts, end_at);
    }
    Some(tokens)
}
