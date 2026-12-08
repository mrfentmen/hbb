//! Port of `plugins/platforms/telegram/telegram_chunking.py` (pinned `a6d60ed`, 251 LOC).
//!
//! Telegram's newline/space split can land inside a MarkdownV2 inline entity. This module
//! closes an entity at a chunk's end and reopens it at the next chunk's start, so both halves
//! render styled instead of being refused (`can't parse entities`) or escaped into literal text.
//!
//! Upstream injects `truncate` (`BasePlatformAdapter.truncate_message`) and `len_fn`
//! (`utf16_len`) from the adapter. Here the caller supplies `truncate(text, budget)` and binds
//! the unit length inside it; `len_fn` and `formatted_len` are callbacks for the raw overflow
//! path. Splitting, escaping, carry planning and whitespace recovery mirror the Python module.

use std::collections::HashSet;

/// Room for the closers a carried entity adds (`||__*_~` = 7) plus a moved trailing backslash.
pub const ENTITY_CARRY_RESERVE: usize = 20;

const MDV2_MARKS: [&str; 5] = ["||", "__", "*", "_", "~"];
const ESCAPED_INDICATOR: &str = " \\(%s/%s\\)";
const RAW_INDICATOR: &str = " (%s/%s)";

type Truncate<'a> = dyn Fn(&str, usize) -> Vec<String> + 'a;
type LenFn<'a> = dyn Fn(&str) -> usize + 'a;

fn starts_with_at(chars: &[char], i: usize, needle: &str) -> bool {
    for (k, c) in (i..).zip(needle.chars()) {
        if chars.get(k) != Some(&c) {
            return false;
        }
    }
    true
}

/// Index past a closing backtick in a single-backtick code span, or `None` if unclosed.
fn code_span_end(chars: &[char], i: usize) -> Option<usize> {
    let n = chars.len();
    let mut end = i + 1;
    while end < n && chars[end] != '`' {
        end += if chars[end] == '\\' { 2 } else { 1 };
    }
    (end < n).then_some(end + 1)
}

/// All positions reachable by consuming display-span elements, longest first (regex greed).
fn display_ends(chars: &[char], start: usize) -> Vec<usize> {
    let n = chars.len();
    let mut seen = vec![false; n + 1];
    let mut stack = vec![start];
    seen[start] = true;
    while let Some(p) = stack.pop() {
        if p >= n {
            continue;
        }
        if p + 1 < n && chars[p] == '\\' && chars[p + 1] != '\n' && !seen[p + 2] {
            seen[p + 2] = true;
            stack.push(p + 2);
        }
        if chars.get(p) == Some(&'`') {
            let mut q = p + 1;
            while q < n && chars[q] != '`' {
                if chars[q] == '\\' && (q + 1 >= n || chars[q + 1] == '\n') {
                    break;
                }
                q += if chars[q] == '\\' { 2 } else { 1 };
            }
            if q < n && !seen[q + 1] {
                seen[q + 1] = true;
                stack.push(q + 1);
            }
        }
        if !matches!(chars.get(p), Some(']' | '\\' | '`')) && !seen[p + 1] {
            seen[p + 1] = true;
            stack.push(p + 1);
        }
    }
    let mut ends: Vec<usize> = (0..=n).filter(|&p| seen[p]).collect();
    ends.reverse();
    ends
}

/// All positions reachable by consuming link-destination elements, longest first.
fn dest_ends(chars: &[char], start: usize) -> Vec<usize> {
    let n = chars.len();
    let mut seen = vec![false; n + 1];
    let mut stack = vec![start];
    seen[start] = true;
    while let Some(p) = stack.pop() {
        if p >= n {
            continue;
        }
        if p + 1 < n && chars[p] == '\\' && chars[p + 1] != '\n' && !seen[p + 2] {
            seen[p + 2] = true;
            stack.push(p + 2);
        }
        if chars[p] != ')' && chars[p] != '\\' && !seen[p + 1] {
            seen[p + 1] = true;
            stack.push(p + 1);
        }
    }
    let mut ends: Vec<usize> = (0..=n).filter(|&p| seen[p]).collect();
    ends.reverse();
    ends
}

/// Index past a MarkdownV2 `[display](destination)` link starting at `text[i]`, or `None`.
fn link_end(chars: &[char], i: usize) -> Option<usize> {
    if chars.get(i) != Some(&'[') || i >= chars.len() {
        return None;
    }
    let n = chars.len();
    for j in display_ends(chars, i + 1) {
        if j + 1 < n && chars[j] == ']' && chars[j + 1] == '(' {
            for k in dest_ends(chars, j + 2) {
                if k < n && chars[k] == ')' {
                    return Some(k + 1);
                }
            }
        }
    }
    None
}

/// Index past an escape, `pre`/`code` span or link starting at `text[i]`, else `i`.
fn mdv2_skip(chars: &[char], i: usize) -> usize {
    let n = chars.len();
    match chars.get(i) {
        Some('\\') => (i + 2).min(n),
        Some('`') if starts_with_at(chars, i, "```") => {
            let mut j = i + 3;
            while j + 2 < n && !(chars[j] == '`' && chars[j + 1] == '`' && chars[j + 2] == '`') {
                j += 1;
            }
            if j + 2 < n {
                j + 3
            } else {
                n
            }
        }
        Some('`') => code_span_end(chars, i).unwrap_or(n),
        Some('[') => link_end(chars, i).unwrap_or(i),
        _ => i,
    }
}

/// End of a line-initial `(?:\*\*)?>+` quote marker.
fn quote_marker_end(chars: &[char], i: usize) -> Option<usize> {
    if chars.get(i) == Some(&'>') {
        let mut end = i;
        while chars.get(end) == Some(&'>') {
            end += 1;
        }
        return Some(end);
    }
    if starts_with_at(chars, i, "**") {
        let mut end = i + 2;
        while chars.get(end) == Some(&'>') {
            end += 1;
        }
        if end > i + 2 {
            return Some(end);
        }
    }
    None
}

/// Inline-style delimiters still open at the end of MarkdownV2 *text*, outermost first.
/// Mirrors the Bot API parser: a marker closes the innermost entity of its kind, else opens
/// one; a line-final `||` on an expandable quote (`**>`) ends the quote, not a spoiler.
pub fn open_mdv2_entities(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let mut stack: Vec<String> = Vec::new();
    let mut expandable = false;
    while i < n {
        let skipped = mdv2_skip(&chars, i);
        if skipped != i {
            i = skipped;
            continue;
        }
        let quote_end = if i == 0 || chars[i - 1] == '\n' {
            quote_marker_end(&chars, i)
        } else {
            None
        };
        if let Some(end) = quote_end {
            expandable = expandable || chars[i] == '*';
            i = end;
            continue;
        }
        if expandable
            && starts_with_at(&chars, i, "||")
            && (i + 2 == n || chars[i + 2] == '\n')
            && stack.last().map(String::as_str) != Some("||")
        {
            expandable = false;
            i += 2;
            continue;
        }
        let mark = MDV2_MARKS.iter().find(|m| starts_with_at(&chars, i, m));
        match mark {
            None => i += 1,
            Some(mark) => {
                if stack.last().map(String::as_str) == Some(*mark) {
                    stack.pop();
                } else {
                    stack.push((*mark).to_string());
                }
                i += mark.chars().count();
            }
        }
    }
    stack
}

/// Byte index of a trailing ` (N/M)` marker, plus its two digit groups.
fn split_indicator(chunk: &str) -> Option<(usize, &str, &str)> {
    let end = if chunk.ends_with('\n') {
        chunk.len() - 1
    } else {
        chunk.len()
    };
    let tail = &chunk[..end];
    if !tail.ends_with(')') {
        return None;
    }
    let slash = tail[..tail.len() - 1].rfind('/')?;
    let m = &tail[slash + 1..tail.len() - 1];
    let open = tail[..slash].rfind('(')?;
    let n = &tail[open + 1..slash];
    if n.is_empty()
        || m.is_empty()
        || !n.bytes().all(|b| b.is_ascii_digit())
        || !m.bytes().all(|b| b.is_ascii_digit())
        || open == 0
        || tail.as_bytes()[open - 1] != b' '
    {
        return None;
    }
    Some((open - 1, n, m))
}

fn format_indicator(template: &str, n: &str, m: &str) -> String {
    template.replacen("%s", n, 1).replacen("%s", m, 1)
}

/// Remove a trailing ` (N/M)` marker, keeping a final newline.
fn strip_indicator(chunk: &str) -> String {
    match split_indicator(chunk) {
        Some((start, _, _)) => {
            let end = if chunk.ends_with('\n') {
                chunk.len() - 1
            } else {
                chunk.len()
            };
            let mut out = String::with_capacity(chunk.len());
            out.push_str(&chunk[..start]);
            out.push_str(&chunk[end..]);
            out
        }
        None => chunk.to_string(),
    }
}

fn is_fence_indicator(value: &str) -> bool {
    let value = value.strip_prefix('\\').unwrap_or(value);
    let Some(rest) = value.strip_prefix('(') else {
        return false;
    };
    let Some((n, rest)) = rest.split_once('/') else {
        return false;
    };
    let (m, _) = if let Some(x) = rest.strip_suffix("\\)") {
        (x, true)
    } else if let Some(x) = rest.strip_suffix(')') {
        (x, false)
    } else {
        return false;
    };
    !n.is_empty()
        && !m.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
        && m.bytes().all(|b| b.is_ascii_digit())
}

/// Move a `(N/M)` marker that `truncate_message()` appended to a synthesized closing fence
/// onto its own line — Telegram rejects ``` \(1/2\) as a fence.
pub fn separate_chunk_indicator_from_fence(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let has_nl = line.ends_with('\n');
        let body = if has_nl {
            &line[..line.len() - 1]
        } else {
            line
        };
        if let Some(indicator) = body.strip_prefix("``` ").filter(|s| is_fence_indicator(s)) {
            out.push_str("```\n");
            out.push_str(indicator);
            if has_nl {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

/// Close each chunk's still-open entities before its `(N/M)` marker and reopen them at the
/// start of the next chunk. `marks_at(index, body)` names the entities to carry out, outermost
/// first. Formatted MarkdownV2 (not `raw`) also moves a backslash cut from the char it escapes.
fn carry<F>(chunks: &[String], mut marks_at: F, indicator: &str, raw: bool) -> Vec<String>
where
    F: FnMut(usize, &str) -> Vec<String>,
{
    let mut out = Vec::with_capacity(chunks.len());
    let mut reopen = String::new();
    let mut carry_text = String::new();
    for (index, chunk) in chunks.iter().enumerate() {
        let found = split_indicator(chunk);
        let piece = match found {
            Some((start, _, _)) => &chunk[..start],
            None => chunk.as_str(),
        };
        let mut body = String::with_capacity(reopen.len() + carry_text.len() + piece.len() + 16);
        body.push_str(&reopen);
        body.push_str(&carry_text);
        body.push_str(piece);
        reopen.clear();
        carry_text.clear();
        let last = index + 1 == chunks.len();
        let trailing = body.chars().rev().take_while(|&c| c == '\\').count();
        if trailing % 2 == 1 && !last && !raw {
            body.pop();
            carry_text.push('\\');
        }
        if !last {
            let marks = marks_at(index, &body);
            reopen = marks.concat();
            for mark in marks.iter().rev() {
                body.push_str(mark);
            }
        }
        if let Some((_, n, m)) = found {
            body.push_str(&format_indicator(indicator, n, m));
        }
        out.push(body);
    }
    out
}

/// Split already-formatted MarkdownV2: carry entities across cuts and escape the `(N/M)`
/// markers. Only a split that carries an entity re-cuts with the carry reserve.
pub fn split_formatted_mdv2(
    formatted: &str,
    max_length: usize,
    truncate: &Truncate,
) -> Vec<String> {
    let chunks = truncate(formatted, max_length);
    if chunks.len() <= 1 {
        return chunks;
    }
    let mut carried = carry(
        &chunks,
        |_, body| open_mdv2_entities(body),
        ESCAPED_INDICATOR,
        false,
    );
    // Same comparison as upstream: a chunk that changed length from the plain re-escaped
    // original gained closers/reopeners (or moved a trailing backslash).
    let changed = carried.iter().zip(&chunks).any(|(chunk, original)| {
        let len = match split_indicator(original) {
            Some((start, n, m)) => {
                let end = if original.ends_with('\n') {
                    original.len() - 1
                } else {
                    original.len()
                };
                let mut normalized = String::with_capacity(original.len());
                normalized.push_str(&original[..start]);
                normalized.push_str(&format_indicator(ESCAPED_INDICATOR, n, m));
                normalized.push_str(&original[end..]);
                normalized.chars().count()
            }
            None => original.chars().count(),
        };
        chunk.chars().count() != len
    });
    if changed {
        let budget = max_length.saturating_sub(ENTITY_CARRY_RESERVE);
        let recut = truncate(formatted, budget);
        carried = carry(
            &recut,
            |_, body| open_mdv2_entities(body),
            ESCAPED_INDICATOR,
            false,
        );
    }
    carried
        .iter()
        .map(|chunk| separate_chunk_indicator_from_fence(chunk))
        .collect()
}

/// `(mark, opens, closes)` for each raw emphasis delimiter outside code, skipping
/// backslash-escaped characters, plus `("\n", false, false)` per line break (`"\n\n"` when a
/// blank line follows). `*` delimits only as `format_message` pairs it; `_` is never a mark.
fn raw_emphasis_tokens(text: &str) -> Vec<(String, bool, bool)> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut masked = chars.clone();
    let mut i = 0;
    while i < n {
        if starts_with_at(&chars, i, "```") {
            let mut j = i + 3;
            while j + 2 < n && !(chars[j] == '`' && chars[j + 1] == '`' && chars[j + 2] == '`') {
                j += 1;
            }
            let end = if j + 2 < n { j + 3 } else { n };
            for c in masked.iter_mut().take(end).skip(i) {
                if *c != '\n' {
                    *c = ' ';
                }
            }
            i = end;
        } else if chars[i] == '`' {
            let mut j = i + 1;
            while j < n && chars[j] != '`' && chars[j] != '\n' {
                j += 1;
            }
            if j < n && chars[j] == '`' {
                for c in masked.iter_mut().take(j + 1).skip(i) {
                    *c = ' ';
                }
                i = j + 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }

    let mut tokens = Vec::new();
    let mut i = 0;
    while i < n {
        let (mut mark, end): (String, usize) = if masked[i] == '\n' {
            (
                if masked.get(i + 1) == Some(&'\n') {
                    "\n\n"
                } else {
                    "\n"
                }
                .into(),
                i + 1,
            )
        } else if masked[i] == '*' {
            let mut j = i;
            while j < n && masked[j] == '*' {
                j += 1;
            }
            (masked[i..j].iter().copied().collect(), j)
        } else if masked[i] == '~' && masked.get(i + 1) == Some(&'~') {
            ("~~".into(), i + 2)
        } else if masked[i] == '|' && masked.get(i + 1) == Some(&'|') {
            ("||".into(), i + 2)
        } else {
            i += 1;
            continue;
        };
        if mark == "\n" || mark == "\n\n" {
            tokens.push((mark, false, false));
            i = end;
            continue;
        }
        let mut start = i;
        let mut slash = start;
        while slash > 0 && masked[slash - 1] == '\\' {
            slash -= 1;
        }
        if (start - slash) % 2 == 1 {
            if mark.chars().count() == 1 || !mark.starts_with('*') {
                i = end;
                continue;
            }
            start += 1;
            mark = mark.chars().skip(1).collect();
        }
        if mark == "~~" || mark == "||" {
            tokens.push((mark, true, true));
            i = end;
            continue;
        }
        let before = (start > 0).then(|| masked[start - 1]);
        let after = masked.get(end).copied();
        tokens.push((
            mark,
            after.is_some_and(|c| !c.is_whitespace()),
            before.is_some_and(|c| !c.is_whitespace()),
        ));
        i = end;
    }
    tokens
}

/// Whitespace `truncate_message` dropped at each cut, read back from `content`.
fn cut_whitespace(content: &str, pieces: &[String]) -> Vec<String> {
    let text: Vec<char> = content.chars().collect();
    let mut gaps = Vec::with_capacity(pieces.len().saturating_sub(1));
    let mut pos = 0usize;
    for piece in pieces.iter().take(pieces.len().saturating_sub(1)) {
        let p: Vec<char> = piece.chars().collect();
        let head: &[char] = if starts_with_at(&p, 0, "```") {
            match p.iter().position(|&c| c == '\n') {
                Some(k) => &p[k + 1..],
                None => &p[..],
            }
        } else {
            &p[..]
        };
        let mut candidates: Vec<&[char]> = vec![&p[..], head];
        for c in [&p[..], head] {
            if c.ends_with(&['\n', '`', '`', '`']) {
                candidates.push(&c[..c.len() - 4]);
            }
        }
        let core = candidates.into_iter().find(|c| text[pos..].starts_with(c));
        let Some(core) = core else {
            gaps.push("\n".into());
            continue;
        };
        let end = pos + core.len();
        pos = end;
        while pos < text.len() && text[pos].is_whitespace() {
            pos += 1;
        }
        gaps.push(text[end..pos].iter().copied().collect());
    }
    gaps
}

/// For each cut: raw emphasis marks open there that the rest of the reply really closes,
/// outermost first. A mark nothing closes is a literal character, not an entity cut by the split.
fn raw_carry_plan(pieces: &[String], gaps: &[String]) -> Vec<Vec<String>> {
    let mut ops: Vec<(String, usize)> = Vec::new();
    let mut stack: Vec<(String, usize, usize, usize)> = Vec::new(); // (mark, id, line, para)
    let mut closed: HashSet<usize> = HashSet::new();
    let mut line = 0usize;
    let mut para = 0usize;
    for (index, piece) in pieces.iter().enumerate() {
        let mut tokens = raw_emphasis_tokens(piece);
        if index + 1 < pieces.len() {
            let gap = &gaps[index];
            if gap.contains('\n') {
                tokens.push((
                    if gap.contains("\n\n") { "\n\n" } else { "\n" }.into(),
                    false,
                    false,
                ));
            }
            tokens.push((String::new(), false, false));
        }
        for (mark, opens, closes) in tokens {
            if mark == "\n" || mark == "\n\n" {
                line += 1;
                if mark == "\n\n" {
                    para += 1;
                }
                continue;
            }
            if mark.is_empty() {
                ops.push(("cut".into(), 0));
                continue;
            }
            loop {
                let stale = match stack.last() {
                    Some(top) => {
                        if top.0 == "**" {
                            top.3 != para
                        } else {
                            top.2 != line
                        }
                    }
                    None => false,
                };
                if !stale {
                    break;
                }
                stack.pop();
            }
            let mut left = mark.clone();
            if closes {
                while !left.is_empty()
                    && stack
                        .last()
                        .is_some_and(|top| left.starts_with(top.0.as_str()))
                {
                    let top = stack.pop().unwrap();
                    closed.insert(top.1);
                    left = left.chars().skip(top.0.chars().count()).collect();
                    ops.push(("pop".into(), top.1));
                }
            }
            if left == mark && opens {
                if left.starts_with('*') {
                    let stars = left.chars().count();
                    for part in (0..stars / 2)
                        .map(|_| "**")
                        .chain((0..stars % 2).map(|_| "*"))
                    {
                        stack.push((part.to_string(), ops.len(), line, para));
                        ops.push((part.to_string(), ops.len()));
                    }
                } else {
                    stack.push((left.clone(), ops.len(), line, para));
                    ops.push((left, ops.len()));
                }
            }
        }
    }
    let mut plan = Vec::new();
    let mut open_marks: Vec<String> = Vec::new();
    for (op, entry) in ops {
        if op == "cut" {
            plan.push(open_marks.clone());
        } else if op == "pop" {
            open_marks.pop();
        } else if closed.contains(&entry) {
            open_marks.push(op);
        }
    }
    plan
}

fn count_mdv2_special(s: &str) -> usize {
    s.chars()
        .filter(|c| {
            matches!(
                c,
                '_' | '*'
                    | '['
                    | ']'
                    | '('
                    | ')'
                    | '~'
                    | '`'
                    | '>'
                    | '#'
                    | '+'
                    | '-'
                    | '='
                    | '|'
                    | '{'
                    | '}'
                    | '.'
                    | '!'
                    | '\\'
            )
        })
        .count()
}

fn worst_formatted(
    chunks: &[String],
    max_length: usize,
    len_fn: &LenFn,
    formatted_len: Option<&LenFn>,
) -> usize {
    let Some(formatted_len) = formatted_len else {
        return 0;
    };
    chunks
        .iter()
        .filter(|c| len_fn(c).saturating_add(count_mdv2_special(c)) > max_length)
        .map(|c| formatted_len(c))
        .max()
        .unwrap_or(0)
}

fn carry_raw(content: &str, chunks: &[String]) -> Vec<String> {
    if chunks.len() <= 1 {
        return chunks.to_vec();
    }
    let pieces: Vec<String> = chunks.iter().map(|c| strip_indicator(c)).collect();
    let gaps = cut_whitespace(content, &pieces);
    let plan = raw_carry_plan(&pieces, &gaps);
    carry(chunks, |index, _| plan[index].clone(), RAW_INDICATOR, true)
}

/// `(raw_chunks, chunks)` for RAW markdown formatted one chunk at a time: emphasis cut across
/// chunks is closed and reopened in `chunks`; `raw_chunks` are the uncarried cuts. A split that
/// grows past `max_length` once formatted is re-cut with the raw budget scaled by the escape
/// ratio, not by the formatted overshoot.
pub fn split_raw_carrying_emphasis(
    content: &str,
    max_length: usize,
    truncate: &Truncate,
    len_fn: &LenFn,
    formatted_len: Option<&LenFn>,
) -> (Vec<String>, Vec<String>) {
    let mut raw = truncate(content, max_length);
    let mut carried = carry_raw(content, &raw);
    let mut budget = if carried == raw {
        max_length
    } else {
        max_length.saturating_sub(ENTITY_CARRY_RESERVE)
    };
    for _ in 0..16 {
        // A cut snaps back to whitespace, so a smaller budget may not move it at once.
        if budget != max_length {
            raw = truncate(content, budget);
            carried = carry_raw(content, &raw);
        }
        let formatted = worst_formatted(&carried, max_length, len_fn, formatted_len);
        if formatted <= max_length {
            break;
        }
        let scaled = budget.saturating_mul(max_length.saturating_sub(ENTITY_CARRY_RESERVE))
            / formatted.max(1);
        budget = budget.saturating_sub(1).min(scaled).max(1);
    }
    (raw, carried)
}
