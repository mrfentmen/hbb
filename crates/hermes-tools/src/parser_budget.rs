//! Work bounds for the approval shell scanners, and the budgeted lexer itself.
//!
//! PARITY: `approval/detection/parser_budget.py` @ a6d60ed (299 LOC, ported 1:1).
//!
//! Two limits (upstream docstring): the real `$(` nesting of the command as
//! its author quoted it (`substitution_depth`), and the steps the shell
//! scanners take during one detection call (`parser_budget`), which ends the
//! scan unfinished so the approval gates ask for a one-shot approval.
//! `_scan_shell` (the one quote/escape state machine behind every scanner)
//! and its substitution-end finders live here because that is where the work
//! is charged.
//!
//! DIVERGENCES (adaptations, same observable behavior for ASCII commands,
//! which is every shell metacharacter):
//! - `contextvars.ContextVar` becomes a thread-local slot (the crate-wide
//!   convention); nested `parser_budget` shares the outer budget exactly like
//!   upstream, and the RAII [`ParserBudgetGuard`] resets it like
//!   `ContextVar.reset(token)`. Bind it (`let _guard = parser_budget(..)`)
//!   or the budget resets immediately.
//! - Upstream `_scan_shell` is a generator (lazy: abandoning it stops the
//!   charge); the Rust [`ScanShell`] iterator is lazy the same way, so an
//!   early return (e.g. balanced-paren found) charges only for steps read.
//! - Step offsets are byte offsets (Python uses code-point indices); every
//!   span splits at ASCII metacharacters, so the two agree on all shell
//!   text and both are slice-safe in their runtime.
//! - `active()` returns presence (`bool`): the budget object cannot be handed
//!   out across the thread-local borrow. `charge`/`memo`/scanners mutate it
//!   in place, which is the only use other modules make of it.
//! - `memo(fn, *args)` keys on the callable; Rust keys on [`MemoKind`] (the
//!   same function identity) plus the owned args. A repeat costs one unit,
//!   exactly like upstream.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use indexmap::IndexMap;
use once_cell::sync::Lazy;
use regex::Regex;
use sha2::{Digest, Sha256};

/// Scanner steps allowed per detection call: one per character lexed, or
/// handed to shlex by a word pass.
///
/// PARITY: `MAX_SCAN_UNITS` (upstream line 33).
pub const MAX_SCAN_UNITS: usize = 4_000_000;
/// Linear allowance per command char.
///
/// PARITY: `SCAN_UNITS_PER_CHAR` (upstream line 33).
pub const SCAN_UNITS_PER_CHAR: usize = 16;

/// Cap on remembered hardline-scan outcomes (insertion-ordered, oldest evicted).
///
/// PARITY: `_MAX_RECORDED_SCANS` (upstream line 98).
const MAX_RECORDED_SCANS: usize = 256;

/// One detection call spent more than its scanner budget.
///
/// PARITY: `ParserBudgetExceeded` (upstream lines 38-39).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParserBudgetExceeded;

impl fmt::Display for ParserBudgetExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "parser budget exceeded")
    }
}

impl std::error::Error for ParserBudgetExceeded {}

/// Which pure scanner call a [`memo`] entry belongs to (the `fn` of
/// upstream `memo(fn, *args)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemoKind {
    /// `_dollar_paren_end(command, start)`.
    DollarParenEnd,
    /// `_backtick_end(command, start)`.
    BacktickEnd,
}

/// The active call's remaining step budget plus its pure-call memo.
///
/// PARITY: `_Budget` (upstream lines 42-53). Private like upstream.
struct Budget {
    remaining: i64,
    memo: HashMap<(MemoKind, String, usize), Option<usize>>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Budget>> = const { RefCell::new(None) };
}

/// Spend `units` of the active budget (no-op outside one); errors once spent.
///
/// PARITY: `_Budget.spend` (upstream lines 51-53).
fn spend(units: i64) -> Result<(), ParserBudgetExceeded> {
    ACTIVE.with(|slot| {
        let mut borrow = slot.borrow_mut();
        if let Some(budget) = borrow.as_mut() {
            budget.remaining -= units;
            if budget.remaining < 0 {
                return Err(ParserBudgetExceeded);
            }
        }
        Ok(())
    })
}

/// RAII guard for [`parser_budget`]: resets the budget on drop when outer.
///
/// PARITY: the `contextlib.contextmanager` token (upstream lines 57-67).
#[derive(Debug)]
pub struct ParserBudgetGuard {
    outer: bool,
}

impl Drop for ParserBudgetGuard {
    fn drop(&mut self) {
        if self.outer {
            ACTIVE.with(|slot| {
                *slot.borrow_mut() = None;
            });
        }
    }
}

/// Bound the scanner work of one detection call on `command`; a nested call
/// shares the outer budget.
///
/// PARITY: `parser_budget(command)` (upstream lines 57-67). The limit counts
/// code points (`command.chars().count()`), like Python `len(command)`.
#[must_use = "bind the guard (let _guard = parser_budget(..)) or the budget resets immediately"]
pub fn parser_budget(command: &str) -> ParserBudgetGuard {
    let already = ACTIVE.with(|slot| slot.borrow().is_some());
    if already {
        return ParserBudgetGuard { outer: false };
    }
    let limit =
        MAX_SCAN_UNITS as i64 + SCAN_UNITS_PER_CHAR as i64 * command.chars().count() as i64;
    ACTIVE.with(|slot| {
        *slot.borrow_mut() = Some(Budget {
            remaining: limit,
            memo: HashMap::new(),
        });
    });
    ParserBudgetGuard { outer: true }
}

/// Whether a detection call currently holds the scanner budget.
///
/// PARITY: `active()` (upstream lines 70-71); returns presence because the
/// thread-local budget cannot be handed out by value.
pub fn active() -> bool {
    ACTIVE.with(|slot| slot.borrow().is_some())
}

/// Spend `units` of the active budget (no-op outside one); errors once spent.
///
/// PARITY: `charge(units)` (upstream lines 74-78).
pub fn charge(units: usize) -> Result<(), ParserBudgetExceeded> {
    spend(units as i64)
}

/// The memoized pure call `kind(*args)` for the active detection call (a
/// plain call outside one). A repeat costs one unit; the work of a fresh call
/// is charged by the scanners it runs.
///
/// PARITY: `memo(fn, *args)` (upstream lines 81-91): `fn` identity is the
/// [`MemoKind`] tag, and the store happens before the one-unit spend, so a
/// spend failure still leaves the fresh value cached.
pub fn memo(
    kind: MemoKind,
    command: &str,
    start: usize,
    compute: impl FnOnce() -> Result<Option<usize>, ParserBudgetExceeded>,
) -> Result<Option<usize>, ParserBudgetExceeded> {
    let has_budget = ACTIVE.with(|slot| slot.borrow().is_some());
    if !has_budget {
        return compute();
    }
    let key = (kind, command.to_owned(), start);
    let hit = ACTIVE.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|budget| budget.memo.get(&key).copied())
    });
    if let Some(cached) = hit {
        spend(1)?;
        return Ok(cached);
    }
    let fresh = compute()?;
    ACTIVE.with(|slot| {
        if let Some(budget) = slot.borrow_mut().as_mut() {
            budget.memo.insert(key, fresh);
        }
    });
    spend(1)?;
    Ok(fresh)
}

/// Whether the last hardline scan of a command finished, so later passes need
/// not repeat it.
///
/// PARITY: `_scans` + `_scans_lock` (upstream lines 96-98).
static SCANS: Lazy<Mutex<IndexMap<Vec<u8>, bool>>> =
    Lazy::new(|| Mutex::new(IndexMap::new()));

/// Digest key for [`record_scan`]/[`recorded_scan`].
///
/// PARITY: `_scan_key` (upstream lines 101-102): SHA-256 over the UTF-8 bytes
/// (Python `surrogatepass` matters only for lone surrogates, which Rust
/// `&str` cannot hold).
fn scan_key(command: &str) -> Vec<u8> {
    Sha256::digest(command.as_bytes()).to_vec()
}

/// Remember whether the hardline scan of `command` read all of it.
///
/// PARITY: `record_scan` (upstream lines 105-111): re-recording moves the key
/// to the newest position; over-cap entries evict oldest first.
pub fn record_scan(command: &str, complete: bool) {
    let key = scan_key(command);
    let mut scans = SCANS.lock().unwrap_or_else(|e| e.into_inner());
    scans.shift_remove(&key);
    scans.insert(key, complete);
    while scans.len() > MAX_RECORDED_SCANS {
        scans.shift_remove_index(0);
    }
}

/// What [`record_scan`] last stored for `command`, or `None`.
///
/// PARITY: `recorded_scan` (upstream lines 114-117).
pub fn recorded_scan(command: &str) -> Option<bool> {
    SCANS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&scan_key(command))
        .copied()
}

/// Whether the `#` at byte offset `index` starts a comment: it must begin a
/// word, and an escaped separator (`echo \ #`) keeps the `#` literal.
///
/// PARITY: `_is_shell_comment_start` from `approval/detection/ansi_c.py`
/// (inlined: the ansi_c module is not ported yet). Defensive `false` on
/// out-of-range input keeps scanning (fail-closed), never panics.
fn is_shell_comment_start(command: &str, index: usize) -> bool {
    let bytes = command.as_bytes();
    if index >= bytes.len() || bytes[index] != b'#' {
        return false;
    }
    if index == 0 {
        return true;
    }
    let Some(prev) = command[..index].chars().next_back() else {
        return false;
    };
    if !(prev.is_whitespace() || ";&|()<>".contains(prev)) {
        return false;
    }
    let prev_start = index - prev.len_utf8();
    let mut j = prev_start;
    while j > 0 && bytes[j - 1] == b'\\' {
        j -= 1;
    }
    (prev_start - j) % 2 == 0
}

static HEREDOC_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"<<(-?)[ \t]*((?:'[^'\n]*'|"[^"\n]*"|\\.|[^\s;&|<>()'"\\])+)"#)
        .expect("heredoc re")
});

/// Split a heredoc `<<` opener at byte offset `i`: `(word, strip_tabs, end)`.
///
/// PARITY: the `_HEREDOC_RE.match(command, i)` use (upstream line 185).
fn match_heredoc(command: &str, i: usize) -> Option<(String, bool, usize)> {
    let caps = HEREDOC_RE
        .captures_at(command, i)
        .filter(|c| c.get(0).is_some_and(|m| m.start() == i))?;
    let strip_tabs = caps.get(1).is_some_and(|m| m.as_str() == "-");
    let word = caps.get(2)?.as_str().to_owned();
    let end = caps.get(0)?.end();
    Some((word, strip_tabs, end))
}

/// Unescape a heredoc word, then drop its quotes.
///
/// PARITY: `re.sub(r"\\(.)", r"\1", word).replace("'", "").replace('"', "")`
/// (upstream line 188): the substitution runs first, so an escaped quote is
/// still removed.
fn unescape_delimiter(word: &str) -> String {
    let mut raw = String::with_capacity(word.len());
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(next) => raw.push(next),
                None => raw.push('\\'),
            }
        } else {
            raw.push(c);
        }
    }
    raw.chars().filter(|&c| c != '\'' && c != '"').collect()
}

/// Bodies of quoted-delimiter heredocs, even after earlier unquoted bodies.
///
/// PARITY: `_quoted_heredoc_body_spans` (upstream lines 123-153). Offsets are
/// byte offsets; every split is at a newline, so all are char boundaries.
fn quoted_heredoc_body_spans(
    command: &str,
    newline: usize,
    pending: &[(String, bool, bool)],
) -> Vec<(usize, usize)> {
    let n = command.len();
    let mut spans = Vec::new();
    let mut cursor = newline;
    for (delimiter, strip_tabs, quoted) in pending {
        let body_start = cursor + 1;
        let mut line = String::new();
        while cursor < n {
            let end = command[cursor + 1..]
                .find('\n')
                .map(|rel| cursor + 1 + rel)
                .unwrap_or(n);
            line.push_str(&command[cursor + 1..end]);
            cursor = end;
            if !quoted
                && end < n
                && line.bytes().rev().take_while(|&c| c == b'\\').count() % 2 == 1
            {
                // A continuation: the next physical line belongs to this one.
                line.pop();
                continue;
            }
            let candidate = if *strip_tabs {
                line.trim_start_matches('\t')
            } else {
                line.as_str()
            };
            if candidate == delimiter.as_str() {
                break;
            }
            line.clear();
        }
        if *quoted {
            spans.push((body_start, cursor));
        }
        if cursor == n {
            break;
        }
    }
    spans
}

/// Deepest `$(` nesting under shell quoting of the raw command.
///
/// PARITY: `substitution_depth` (upstream lines 156-219): a quoted `)` or
/// `$(` is data, `\"` inside double quotes is one literal quote, double
/// quotes nest per level, a single-quoted region is literal at its level but
/// measured as its own script on top of the current depth, and comments plus
/// quoted-delimiter heredoc bodies are data.
pub fn substitution_depth(command: &str) -> usize {
    let bytes = command.as_bytes();
    let n = bytes.len();
    // Per open `$(`: (quote state, unquoted `(` count, is `$((`).
    let mut frames: Vec<(Option<char>, usize, bool)> = vec![(None, 0, false)];
    let mut heredocs: Vec<(String, bool, bool)> = Vec::new();
    let mut skip_spans: Vec<(usize, usize)> = Vec::new();
    let mut deepest = 0usize;
    let mut i = 0usize;
    while i < n {
        if !skip_spans.is_empty() && i == skip_spans[0].0 {
            i = skip_spans.remove(0).1;
            continue;
        }
        let ch = bytes[i];
        let frame = frames.len() - 1;
        // A `#` glued to a `)` that closes `$(`/`$((` is inside the same word,
        // so it is literal and what follows runs.
        if ch == b'#'
            && frames[frame].0.is_none()
            && (i == 0 || bytes[i - 1] != b')')
            && is_shell_comment_start(command, i)
        {
            match command[i..].find('\n') {
                Some(rel) => {
                    i += rel;
                    continue;
                }
                None => break,
            }
        }
        // A here-string, not a heredoc.
        if ch == b'<' && command[i..].starts_with("<<<") {
            i += 3;
            continue;
        }
        if ch == b'<' && frames[frame].0.is_none() && !frames[frame].2 {
            if let Some((word, strip_tabs, end)) = match_heredoc(command, i) {
                let quoted = word.chars().any(|c| c == '\'' || c == '"' || c == '\\');
                heredocs.push((unescape_delimiter(&word), strip_tabs, quoted));
                i = end;
                continue;
            }
        }
        if ch == b'\n' && frames[frame].0.is_none() && !heredocs.is_empty() {
            let mut spans = quoted_heredoc_body_spans(command, i, &heredocs);
            skip_spans.append(&mut spans);
            heredocs.clear();
        }
        if ch == b'\'' && frames[frame].0.is_none() {
            let end = command[i + 1..].find('\'').map(|rel| i + 1 + rel).unwrap_or(n);
            let base = frames.len() - 1;
            deepest = deepest.max(base + substitution_depth(&command[i + 1..end]));
            i = end;
        } else if ch == b'\\' {
            i += 1;
        } else if ch == b'$' && command[i + 1..].starts_with('(') {
            let double = command[i + 1..].starts_with("((");
            frames.push((None, 0, double));
            deepest = deepest.max(frames.len() - 1);
            i += 1;
        } else if frames[frame].0 == Some('"') {
            if ch == b'"' {
                frames[frame].0 = None;
            }
        } else if ch == b'"' {
            frames[frame].0 = Some('"');
        } else if ch == b'(' {
            frames[frame].1 += 1;
        } else if ch == b')' {
            if frames[frame].1 > 0 {
                frames[frame].1 -= 1;
            } else if frames.len() > 1 {
                frames.pop();
            }
        }
        i += 1;
    }
    deepest
}

/// One lexical step of [`_scan_shell`].
///
/// PARITY: the yielded `(kind, i, j, quote)` tuple (upstream lines 225-236);
/// `j` is `None` only for the unterminated-substitution stop step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanStep {
    /// `char` (one char), `esc`, `quote`, `subst`, or `comment`.
    pub kind: ScanKind,
    /// Byte offset the step starts at.
    pub i: usize,
    /// Byte offset the step ends at (`None`: unterminated stop step).
    pub j: Option<usize>,
    /// Quote state the step was read in (`None`, `'`, or `"`).
    pub quote: Option<char>,
}

/// Lexical step kinds of [`_scan_shell`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanKind {
    /// One char.
    Char,
    /// Backslash plus the char it escapes (never inside single quotes).
    Esc,
    /// An opening/closing quote char.
    Quote,
    /// A `$(...)` / backtick / `${...}` span.
    Subst,
    /// A comment span (only with `comments`).
    Comment,
}

/// Byte width of the char at `index` (index must be a char boundary).
fn char_width_at(text: &str, index: usize) -> usize {
    text[index..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)
}

/// The lazy quote/escape state machine behind every detection scanner.
///
/// PARITY: `_scan_shell` (upstream lines 222-273). A generator upstream, an
/// [`Iterator`] here (abandoning it stops the per-step charge exactly like
/// abandoning the generator). `subst` holds `u` (unquoted) and/or `q`
/// (double-quoted); `brace` adds unquoted `${...}`; `stop_unterminated`
/// yields one `Subst` step with `j == None` and ends the scan; `comments`
/// yields `Comment` spans without interpreting their quote syntax.
#[allow(clippy::too_many_arguments)]
pub fn _scan_shell<'a>(
    text: &'a str,
    start: usize,
    end: Option<usize>,
    subst: &str,
    brace: bool,
    stop_unterminated: bool,
    naive_backtick: bool,
    comments: bool,
) -> ScanShell<'a> {
    let len = text.len();
    let mut lo = start.min(len);
    while lo < len && !text.is_char_boundary(lo) {
        lo += 1;
    }
    let mut hi = end.unwrap_or(len).min(len);
    while hi > lo && !text.is_char_boundary(hi) {
        hi -= 1;
    }
    ScanShell {
        text,
        n: hi,
        i: lo,
        quote: None,
        subst_u: subst.contains('u'),
        subst_q: subst.contains('q'),
        brace,
        stop_unterminated,
        naive_backtick,
        comments,
        finished: false,
    }
}

/// Lazy scanner over `text[start..end]`; see [`_scan_shell`].
pub struct ScanShell<'a> {
    text: &'a str,
    n: usize,
    i: usize,
    quote: Option<char>,
    subst_u: bool,
    subst_q: bool,
    brace: bool,
    stop_unterminated: bool,
    naive_backtick: bool,
    comments: bool,
    finished: bool,
}

impl Iterator for ScanShell<'_> {
    type Item = Result<ScanStep, ParserBudgetExceeded>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished || self.i >= self.n {
            return None;
        }
        // One unit per lexed char; inline, this loop is the hot path.
        if spend(1).is_err() {
            self.finished = true;
            return Some(Err(ParserBudgetExceeded));
        }
        let bytes = self.text.as_bytes();
        let i = self.i;
        let ch = bytes[i];
        let at_comment = self.comments
            && self.quote.is_none()
            && ch == b'#'
            && is_shell_comment_start(self.text, i);
        if at_comment {
            let j = self.text[i..self.n].find('\n').map(|rel| i + rel).unwrap_or(self.n);
            self.i = j;
            return Some(Ok(ScanStep {
                kind: ScanKind::Comment,
                i,
                j: Some(j),
                quote: None,
            }));
        }
        if self.quote != Some('\'') && ch == b'\\' && i + 1 < self.n {
            let j = i + 1 + char_width_at(self.text, i + 1);
            self.i = j;
            return Some(Ok(ScanStep {
                kind: ScanKind::Esc,
                i,
                j: Some(j),
                quote: self.quote,
            }));
        }
        let is_close = self.quote.is_some() && Some(ch as char) == self.quote;
        let is_open = self.quote.is_none() && (ch == b'\'' || ch == b'"');
        if is_close || is_open {
            let j = i + 1;
            let step = ScanStep {
                kind: ScanKind::Quote,
                i,
                j: Some(j),
                quote: self.quote,
            };
            self.quote = if self.quote.is_some() { None } else { Some(ch as char) };
            self.i = j;
            return Some(Ok(step));
        }
        let want = if self.quote.is_some() { self.subst_q } else { self.subst_u };
        let is_backtick = ch == b'`';
        let is_dollar_paren = self.text[i..].starts_with("$(");
        let is_brace = self.brace && self.quote.is_none() && self.text[i..].starts_with("${");
        if self.quote != Some('\'') && want && (is_backtick || is_dollar_paren || is_brace) {
            let close = if ch == b'`' {
                if self.naive_backtick {
                    self.text[i + 1..self.n].find('`').map(|rel| i + 1 + rel + 1)
                } else {
                    match scan_backtick_end(self.text, i) {
                        Ok(close) => close,
                        Err(e) => {
                            self.finished = true;
                            return Some(Err(e));
                        }
                    }
                }
            } else if self.text[i..].starts_with("$(") {
                match scan_dollar_paren_end(self.text, i) {
                    Ok(close) => close,
                    Err(e) => {
                        self.finished = true;
                        return Some(Err(e));
                    }
                }
            } else {
                self.text[i + 2..self.n].find('}').map(|rel| i + 2 + rel + 1)
            };
            if let Some(j) = close {
                self.i = j;
                return Some(Ok(ScanStep {
                    kind: ScanKind::Subst,
                    i,
                    j: Some(j),
                    quote: self.quote,
                }));
            }
            if self.stop_unterminated {
                self.finished = true;
                self.i = self.n;
                return Some(Ok(ScanStep {
                    kind: ScanKind::Subst,
                    i,
                    j: None,
                    quote: self.quote,
                }));
            }
        }
        let j = (i + char_width_at(self.text, i)).min(self.n);
        self.i = j;
        Some(Ok(ScanStep {
            kind: ScanKind::Char,
            i,
            j: Some(j),
            quote: self.quote,
        }))
    }
}

/// Return the offset after a balanced `$(...)` command substitution.
///
/// PARITY: `_scan_dollar_paren_end` (upstream lines 276-278, memoized).
pub fn scan_dollar_paren_end(
    command: &str,
    start: usize,
) -> Result<Option<usize>, ParserBudgetExceeded> {
    memo(MemoKind::DollarParenEnd, command, start, || {
        dollar_paren_end(command, start)
    })
}

/// Balanced-`$(...)` end without the memo.
///
/// PARITY: `_dollar_paren_end` (upstream lines 281-288).
fn dollar_paren_end(command: &str, start: usize) -> Result<Option<usize>, ParserBudgetExceeded> {
    let bytes = command.as_bytes();
    let mut depth = 1i32;
    let from = start.saturating_add(2).min(command.len());
    let scanner = _scan_shell(command, from, None, "", false, false, false, false);
    for step in scanner {
        let step = step?;
        if step.kind == ScanKind::Char && step.quote.is_none() {
            if command[step.i..].starts_with("$(") {
                depth += 1;
            }
            if bytes.get(step.i).copied() == Some(b')') {
                depth -= 1;
            }
            if depth == 0 {
                return Ok(step.j);
            }
        }
    }
    Ok(None)
}

/// Return the offset after a backtick command substitution.
///
/// PARITY: `_scan_backtick_end` (upstream lines 291-292, memoized).
pub fn scan_backtick_end(
    command: &str,
    start: usize,
) -> Result<Option<usize>, ParserBudgetExceeded> {
    memo(MemoKind::BacktickEnd, command, start, || {
        backtick_end(command, start)
    })
}

static BACKTICK_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?s:(?:\\.|[^`\\])*)`").expect("backtick end re"));

/// Backtick end without the memo: backticks have no quote awareness, only a
/// backslash escapes the next char.
///
/// PARITY: `_backtick_end` (upstream lines 295-298); the charge is code-point
/// length, like Python `len()`.
fn backtick_end(command: &str, start: usize) -> Result<Option<usize>, ParserBudgetExceeded> {
    if start >= command.len() {
        return Ok(None);
    }
    let from = start.saturating_add(1).min(command.len());
    let matched = BACKTICK_RE.find_at(command, from).filter(|m| m.start() == from);
    let end = matched.map(|m| m.end()).unwrap_or(command.len());
    charge(command.get(start..end).map(|s| s.chars().count()).unwrap_or(0))?;
    Ok(matched.map(|m| m.end()))
}
