//! Port of `plugins/platforms/telegram/rich_markdown.py` (pinned `a6d60ed`):
//! Telegram rich-message normalization — literal hash escaping, soft-break
//! injection, and the reset that keeps ordered lists after prose parseable.
//!
//! The upstream patterns are ASCII-class regular expressions. This crate has no
//! regex dependency, so each one is a linear scan with the same match positions.
//! Byte offsets are used throughout; every match boundary falls on an ASCII
//! character, so non-ASCII content passes through untouched.

use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Hash,
    Literal,
}

#[derive(Clone, Copy)]
enum Kind {
    Fence {
        prefix_end: usize,
        fence_start: usize,
        fence_end: usize,
    },
    Tick,
    Math,
    Hash {
        hashes_start: usize,
        hashes_end: usize,
    },
}

#[derive(Clone, Copy)]
struct Token {
    start: usize,
    end: usize,
    kind: Kind,
}

struct FenceMatch {
    start: usize,
    end: usize,
    prefix_end: usize,
    fence_start: usize,
    fence_end: usize,
}

/// Positions the literal-region scan needs: backtick runs, paragraph ends for
/// inline-span pairing, and `$$`/math-break positions for display math.
struct Index {
    run_starts: Vec<usize>,
    run_ends: Vec<usize>,
    starts_by_len: HashMap<usize, Vec<usize>>,
    breaks: Vec<usize>,
    math_delims: Vec<usize>,
    math_breaks: Vec<usize>,
}

fn is_hspace(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}

fn bisect_left(values: &[usize], value: usize) -> usize {
    values.partition_point(|&v| v < value)
}

fn bisect_right(values: &[usize], value: usize) -> usize {
    values.partition_point(|&v| v <= value)
}

/// Python `str.expandtabs(4)`: tab stops are counted in characters, not bytes.
fn expand_tabs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut column = 0usize;
    for c in text.chars() {
        match c {
            '\t' => {
                let count = 4 - column % 4;
                for _ in 0..count {
                    out.push(' ');
                }
                column += count;
            }
            '\n' | '\r' => {
                out.push(c);
                column = 0;
            }
            _ => {
                out.push(c);
                column += 1;
            }
        }
    }
    out
}

/// `_BLOCK_PREFIX`: leading whitespace plus quote/list markers.
fn scan_block_prefix(text: &str, pos: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = pos;
    while i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
    }
    loop {
        let before = i;
        if i < bytes.len() && bytes[i] == b'>' {
            i += 1;
            if i < bytes.len() && is_hspace(bytes[i]) {
                i += 1;
            }
        } else if i + 1 < bytes.len()
            && matches!(bytes[i], b'-' | b'+' | b'*')
            && is_hspace(bytes[i + 1])
        {
            i += 1;
            while i < bytes.len() && is_hspace(bytes[i]) {
                i += 1;
            }
        } else {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i
                && j + 1 < bytes.len()
                && matches!(bytes[j], b'.' | b')')
                && is_hspace(bytes[j + 1])
            {
                i = j + 1;
                while i < bytes.len() && is_hspace(bytes[i]) {
                    i += 1;
                }
            }
        }
        if i == before {
            break;
        }
    }
    i
}

/// `_container_markers`: quote markers are -1, list markers their expanded
/// content indent. The second value is the opener's indent past the markers.
fn container_markers(prefix: &str) -> (Vec<i32>, usize) {
    let bytes = prefix.as_bytes();
    let mut pos = 0usize;
    let mut containers = Vec::new();
    loop {
        let group_start = pos;
        while pos < bytes.len() && is_hspace(bytes[pos]) {
            pos += 1;
        }
        if pos < bytes.len() && bytes[pos] == b'>' {
            pos += 1;
            if pos < bytes.len() && is_hspace(bytes[pos]) {
                pos += 1;
            }
            containers.push(-1);
            continue;
        }

        let marker_start = pos;
        if pos < bytes.len() && matches!(bytes[pos], b'-' | b'+' | b'*') {
            pos += 1;
        } else {
            let mut j = pos;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > pos && j < bytes.len() && matches!(bytes[j], b'.' | b')') {
                pos = j + 1;
            } else {
                pos = marker_start;
            }
        }
        if pos == marker_start {
            pos = group_start;
            break;
        }
        let space_start = pos;
        while pos < bytes.len() && is_hspace(bytes[pos]) {
            pos += 1;
        }
        if pos == space_start {
            pos = group_start;
            break;
        }
        containers.push(expand_tabs(&prefix[group_start..pos]).len() as i32);
    }
    (containers, expand_tabs(&prefix[pos..]).len())
}

/// `_previous_line`, with tab expansion for the list-item width check.
fn previous_line(text: &str, pos: usize) -> Option<String> {
    let bytes = text.as_bytes();
    let mut end = pos as isize - 1;
    while end > 0 {
        let e = end as usize;
        let start = bytes[..e].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1);
        let line = &text[start..e];
        if !line.trim().is_empty() {
            return Some(expand_tabs(line));
        }
        end = start as isize - 1;
    }
    None
}

/// `_LIST_ITEM_RE`: `(end, len(group(0)))`.
fn list_item(line: &str) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i] == b' ' {
        i += 1;
    }
    if i < bytes.len() && matches!(bytes[i], b'-' | b'+' | b'*') {
        i += 1;
    } else {
        let mut j = i;
        let mut digits = 0usize;
        while j < bytes.len() && bytes[j].is_ascii_digit() && digits < 9 {
            j += 1;
            digits += 1;
        }
        if digits == 0 || j >= bytes.len() || !matches!(bytes[j], b'.' | b')') {
            return None;
        }
        i = j + 1;
    }
    let space_start = i;
    while i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
    }
    if i > space_start {
        if i == bytes.len() {
            return Some((i, i)); // `[ \t]*$`
        }
        if !line[i..].chars().next().is_some_and(char::is_whitespace) {
            return Some((i, i)); // `[ \t]+(?=\S)`
        }
    }
    if i == bytes.len() {
        Some((i, i))
    } else {
        None
    }
}

/// `_FENCE_CLOSE_RE` on an expanded line: leading spaces, run char/length,
/// trailing whitespace only.
fn close_fence(line: &str) -> Option<(usize, u8, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i] == b' ' {
        i += 1;
    }
    let lead = i;
    if i >= bytes.len() || !matches!(bytes[i], b'`' | b'~') {
        return None;
    }
    let run_char = bytes[i];
    let start = i;
    while i < bytes.len() && bytes[i] == run_char {
        i += 1;
    }
    let run_len = i - start;
    if run_len < 3 {
        return None;
    }
    while i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
    }
    if i == bytes.len() {
        Some((lead, run_char, run_len))
    } else {
        None
    }
}

/// Upstream `closes_fence`: same closer rule the rich-parts splitter uses.
pub fn closes_fence(line: &str, fence: &str) -> bool {
    let stripped = line.trim_start_matches(|c: char| c == ' ' || c == '\t');
    let expanded = expand_tabs(stripped);
    match close_fence(&expanded) {
        Some((_, run_char, run_len)) => {
            fence.as_bytes().first() == Some(&run_char) && run_len >= fence.len()
        }
        None => false,
    }
}

/// Upstream `fence_opener`: `[ \t]*` then a backtick run whose info string
/// holds no backtick, or a tilde run. Blockquote/list prefixes do not count.
pub fn fence_opener(line: &str) -> Option<&str> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
    }
    fence_run(line, i, bytes.len())
}

fn fence_run(line: &str, start: usize, end: usize) -> Option<&str> {
    let bytes = line.as_bytes();
    if start >= end || !matches!(bytes[start], b'`' | b'~') {
        return None;
    }
    let run_char = bytes[start];
    let mut i = start;
    while i < end && bytes[i] == run_char {
        i += 1;
    }
    if i - start < 3 {
        return None;
    }
    if run_char == b'`' && line[i..end].contains('`') {
        return None;
    }
    Some(&line[start..i])
}

fn fence_at_line(text: &str, line_start: usize) -> Option<FenceMatch> {
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |p| line_start + p);
    let prefix_end = scan_block_prefix(text, line_start);
    let fence_start = prefix_end;
    let fence = fence_run(text, fence_start, line_end)?;
    Some(FenceMatch {
        start: line_start,
        end: line_end,
        prefix_end,
        fence_start,
        fence_end: fence_start + fence.len(),
    })
}

/// `_fence_layout`.
fn fence_layout(text: &str, fence: &FenceMatch) -> Option<(Vec<i32>, usize)> {
    let prefix = &text[fence.start..fence.prefix_end];
    let (mut containers, mut indent) = container_markers(prefix);
    if !containers.is_empty() || indent == 0 {
        return if indent < 4 { Some((containers, 3)) } else { None };
    }

    let line = previous_line(text, fence.start);
    let item = line.as_deref().and_then(list_item);
    let width = match (&line, item) {
        (Some(previous), Some((end, group_len))) => {
            if end < previous.len() {
                group_len
            } else {
                previous[..group_len].trim_end().len() + 1
            }
        }
        _ => 0,
    };

    let before = fence.start.saturating_sub(1);
    let above_start = text[..before].rfind('\n').map_or(0, |p| p + 1);
    let above = &text[above_start..before];
    let item = if let (Some(previous), Some((end, _))) = (&line, item) {
        if end == previous.len() && above.trim().is_empty() {
            None
        } else {
            item
        }
    } else {
        item
    };

    if item.is_some() && width <= indent {
        indent -= width;
        return if indent < 4 {
            Some((vec![width as i32], 3))
        } else {
            None
        };
    }
    if let Some(previous) = &line {
        if indent >= 4 && previous.len() - previous.trim_start_matches(' ').len() >= 2 {
            return Some((Vec::new(), indent));
        }
    }
    if indent < 4 {
        Some((containers, 3))
    } else {
        None
    }
}

fn quote_marker(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i] == b' ' && i < 3 {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'>' {
        i += 1;
        if i < bytes.len() && is_hspace(bytes[i]) {
            i += 1;
        }
        Some(i)
    } else {
        None
    }
}

/// `_fence_end`: closer line, end of its container, or end of a streaming draft.
fn fence_end(text: &str, fence: &FenceMatch, layout: &(Vec<i32>, usize)) -> usize {
    let run = &text[fence.fence_start..fence.fence_end];
    let run_char = run.as_bytes()[0];
    let run_len = run.len();
    let (containers, max_indent) = (&layout.0, layout.1);
    let mut line_end = fence.end;
    while line_end < text.len() {
        let line_start = line_end + 1;
        let next_end = text[line_start..]
            .find('\n')
            .map_or(text.len(), |p| line_start + p);
        let mut rest = expand_tabs(&text[line_start..next_end]);
        for &need in containers {
            if need < 0 {
                match quote_marker(&rest) {
                    Some(end) => rest = rest[end..].to_string(),
                    None => return line_start - 1,
                }
            } else if !rest.trim().is_empty() {
                let lead = rest.len() - rest.trim_start_matches(' ').len();
                if lead < need as usize {
                    return line_start - 1;
                }
                rest = rest[need as usize..].to_string();
            }
        }
        if let Some((lead, char_at, len_at)) = close_fence(&rest) {
            if char_at == run_char && len_at >= run_len && lead <= max_indent {
                return next_end;
            }
        }
        line_end = next_end;
    }
    text.len()
}

fn blank_ahead(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let mut i = pos;
    while i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
    }
    i < bytes.len() && bytes[i] == b'\n'
}

fn heading_ahead(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let mut i = pos;
    let mut spaces = 0;
    while i < bytes.len() && bytes[i] == b' ' && spaces < 3 {
        i += 1;
        spaces += 1;
    }
    let mut hashes = 0;
    while i < bytes.len() && bytes[i] == b'#' && hashes < 6 {
        i += 1;
        hashes += 1;
    }
    if hashes == 0 {
        return false;
    }
    i == bytes.len() || bytes[i] == b'\n' || is_hspace(bytes[i])
}

fn heading_line_end(text: &str, pos: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = pos;
    let mut spaces = 0;
    while i < bytes.len() && bytes[i] == b' ' && spaces < 3 {
        i += 1;
        spaces += 1;
    }
    let mut hashes = 0;
    while i < bytes.len() && bytes[i] == b'#' && hashes < 6 {
        i += 1;
        hashes += 1;
    }
    if hashes == 0 {
        return None;
    }
    if i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
        while i < bytes.len() && bytes[i] != b'\n' {
            i += 1;
        }
    }
    if i < bytes.len() && bytes[i] == b'\n' {
        Some(i)
    } else {
        None
    }
}

fn list_interrupt_ahead(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let mut i = pos;
    let mut spaces = 0;
    while i < bytes.len() && bytes[i] == b' ' && spaces < 3 {
        i += 1;
        spaces += 1;
    }
    while i < bytes.len() && bytes[i] == b'>' {
        i += 1;
        while i < bytes.len() && is_hspace(bytes[i]) {
            i += 1;
        }
    }
    if i < bytes.len() && matches!(bytes[i], b'-' | b'+' | b'*') {
        i += 1;
    } else if i + 1 < bytes.len() && bytes[i] == b'1' && matches!(bytes[i + 1], b'.' | b')') {
        i += 2;
    } else {
        return false;
    }
    if i >= bytes.len() || !is_hspace(bytes[i]) {
        return false;
    }
    while i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
    }
    i < bytes.len() && !text[i..].chars().next().is_some_and(char::is_whitespace)
}

fn fence_ahead(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let mut i = pos;
    let mut spaces = 0;
    while i < bytes.len() && bytes[i] == b' ' && spaces < 3 {
        i += 1;
        spaces += 1;
    }
    loop {
        if i < bytes.len() && bytes[i] == b'>' {
            i += 1;
            while i < bytes.len() && is_hspace(bytes[i]) {
                i += 1;
            }
        } else if i + 1 < bytes.len()
            && matches!(bytes[i], b'-' | b'+' | b'*')
            && is_hspace(bytes[i + 1])
        {
            i += 1;
            while i < bytes.len() && is_hspace(bytes[i]) {
                i += 1;
            }
        } else if i + 2 < bytes.len()
            && bytes[i] == b'1'
            && matches!(bytes[i + 1], b'.' | b')')
            && is_hspace(bytes[i + 2])
        {
            i += 2;
            while i < bytes.len() && is_hspace(bytes[i]) {
                i += 1;
            }
        } else {
            break;
        }
    }
    if i >= bytes.len() {
        return false;
    }
    let start = i;
    while i < bytes.len() && (bytes[i] == b'`' || bytes[i] == b'~') && bytes[i] == bytes[start] {
        i += 1;
    }
    if i - start < 3 {
        return false;
    }
    if bytes[start] == b'`' {
        let rest_end = text[i..].find('\n').map_or(text.len(), |p| i + p);
        !text[i..rest_end].contains('`')
    } else {
        true
    }
}

fn paragraph_breaks(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let next = i + 1;
            if blank_ahead(text, next)
                || heading_ahead(text, next)
                || list_interrupt_ahead(text, next)
                || fence_ahead(text, next)
            {
                out.push(next);
            }
            i += 1;
            continue;
        }
        if (i == 0 || bytes[i - 1] == b'\n') && i < bytes.len() {
            if let Some(end) = heading_line_end(text, i) {
                out.push(end);
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn tilde_fence_ahead(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let mut i = pos;
    let mut spaces = 0;
    while i < bytes.len() && bytes[i] == b' ' && spaces < 3 {
        i += 1;
        spaces += 1;
    }
    loop {
        if i < bytes.len() && bytes[i] == b'>' {
            i += 1;
            while i < bytes.len() && is_hspace(bytes[i]) {
                i += 1;
            }
        } else if i + 1 < bytes.len()
            && matches!(bytes[i], b'-' | b'+' | b'*')
            && is_hspace(bytes[i + 1])
        {
            i += 1;
            while i < bytes.len() && is_hspace(bytes[i]) {
                i += 1;
            }
        } else {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i
                && j + 1 < bytes.len()
                && matches!(bytes[j], b'.' | b')')
                && is_hspace(bytes[j + 1])
            {
                i = j + 1;
                while i < bytes.len() && is_hspace(bytes[i]) {
                    i += 1;
                }
            } else {
                break;
            }
        }
    }
    let start = i;
    while i < bytes.len() && bytes[i] == b'~' {
        i += 1;
    }
    i - start >= 3
}

fn math_breaks(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'\n' {
            continue;
        }
        let mut k = i + 1;
        while k < bytes.len() && is_hspace(bytes[k]) {
            k += 1;
        }
        while k < bytes.len() && bytes[k] == b'>' {
            k += 1;
            while k < bytes.len() && is_hspace(bytes[k]) {
                k += 1;
            }
        }
        if k == bytes.len() || bytes[k] == b'\n' || tilde_fence_ahead(text, i + 1) {
            out.push(i);
        }
    }
    out
}

impl Index {
    fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut run_starts = Vec::new();
        let mut run_ends = Vec::new();
        let mut starts_by_len: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != b'`' {
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            run_starts.push(start);
            run_ends.push(i);
            starts_by_len.entry(i - start).or_default().push(start);
        }

        let mut math_delims = Vec::new();
        i = 0;
        while i + 1 < bytes.len() {
            if bytes[i] == b'$' && bytes[i + 1] == b'$' {
                math_delims.push(i);
                i += 2;
            } else {
                i += 1;
            }
        }

        Self {
            run_starts,
            run_ends,
            starts_by_len,
            breaks: paragraph_breaks(text),
            math_delims,
            math_breaks: math_breaks(text),
        }
    }
}

fn first_line_start(text: &str, pos: usize) -> Option<usize> {
    if pos == 0 || text.as_bytes().get(pos.wrapping_sub(1)) == Some(&b'\n') {
        Some(pos)
    } else {
        text[pos..].find('\n').map(|p| pos + p + 1)
    }
}

fn next_line_start(text: &str, line_start: usize) -> Option<usize> {
    text[line_start..].find('\n').map(|p| line_start + p + 1)
}

fn hash_at_line(text: &str, line_start: usize) -> Option<Token> {
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |p| line_start + p);
    let prefix_end = scan_block_prefix(text, line_start);
    if prefix_end >= line_end || text.as_bytes()[prefix_end] != b'#' {
        return None;
    }
    let mut hashes_end = prefix_end;
    while hashes_end < line_end && text.as_bytes()[hashes_end] == b'#' {
        hashes_end += 1;
    }
    for end in (prefix_end + 1..=hashes_end).rev() {
        let Some(c) = text[end..].chars().next() else {
            continue;
        };
        if !c.is_whitespace() && c != '#' {
            return Some(Token {
                start: line_start,
                end,
                kind: Kind::Hash {
                    hashes_start: prefix_end,
                    hashes_end: end,
                },
            });
        }
    }
    None
}

fn find(text: &str, pos: usize, needle: &str) -> Option<usize> {
    text[pos..].find(needle).map(|p| pos + p)
}

/// Next token of the upstream literal-region alternation, leftmost match wins.
fn next_token(text: &str, pos: usize, mode: Mode) -> Option<Token> {
    let mut best: Option<Token> = None;
    let mut consider = |token: Token| {
        if best.is_none_or(|current: Token| token.start < current.start) {
            best = Some(token);
        }
    };

    let mut line = first_line_start(text, pos);
    while let Some(start) = line {
        if let Some(fence) = fence_at_line(text, start) {
            consider(Token {
                start: fence.start,
                end: fence.end,
                kind: Kind::Fence {
                    prefix_end: fence.prefix_end,
                    fence_start: fence.fence_start,
                    fence_end: fence.fence_end,
                },
            });
            break;
        }
        line = next_line_start(text, start);
    }

    if let Some(start) = find(text, pos, "`") {
        consider(Token {
            start,
            end: start + 1,
            kind: Kind::Tick,
        });
    }
    if let Some(start) = find(text, pos, "$$") {
        consider(Token {
            start,
            end: start + 2,
            kind: Kind::Math,
        });
    }
    if mode == Mode::Hash {
        let mut line = first_line_start(text, pos);
        while let Some(start) = line {
            if let Some(token) = hash_at_line(text, start) {
                consider(token);
                break;
            }
            line = next_line_start(text, start);
        }
    }
    best
}

/// `bisect_left(delims, after)` etc. from `_math_end`.
fn math_end(after: usize, index: &Index, size: usize) -> usize {
    let d = bisect_left(&index.math_delims, after);
    let b = bisect_left(&index.math_breaks, after);
    let t = bisect_left(&index.run_starts, after);
    let limit = index
        .math_breaks
        .get(b)
        .copied()
        .unwrap_or(size)
        .min(index.run_starts.get(t).copied().unwrap_or(size));
    if let Some(&delimiter) = index.math_delims.get(d) {
        if delimiter + 2 <= limit {
            return delimiter + 2;
        }
        return after;
    }
    if limit == size {
        size
    } else {
        after
    }
}

/// Advance past one token. The yielded span is the literal region a caller
/// must skip; fences carry their own flag for the list-separation pass.
fn advance(text: &str, index: &Index, token: Token) -> (usize, Option<(usize, usize, bool)>) {
    match token.kind {
        Kind::Fence {
            prefix_end,
            fence_start,
            fence_end,
        } => {
            let start = token.start;
            let fence = FenceMatch {
                start,
                end: token.end,
                prefix_end,
                fence_start,
                fence_end,
            };
            match fence_layout(text, &fence) {
                None => (fence_start, None),
                Some(layout) => {
                    let end = fence_end(text, &fence, &layout);
                    (end, Some((start, end, true)))
                }
            }
        }
        Kind::Math => {
            let end = math_end(token.end, index, text.len());
            if end > token.end {
                (end, Some((token.start, end, false)))
            } else {
                (end, None)
            }
        }
        Kind::Tick => {
            let run_position = bisect_right(&index.run_starts, token.start).saturating_sub(1);
            let run_end = index.run_ends[run_position];
            let mut start = token.start;
            let mut slash = start;
            let bytes = text.as_bytes();
            while slash > 0 && bytes[slash - 1] == b'\\' {
                slash -= 1;
            }
            start += (start - slash) % 2;
            let run_len = run_end - start;
            if let Some(same_len) = index.starts_by_len.get(&run_len) {
                let i = bisect_right(same_len, run_end);
                let b = bisect_left(&index.breaks, run_end);
                if start < run_end
                    && i < same_len.len()
                    && (b == index.breaks.len() || same_len[i] < index.breaks[b])
                {
                    let end = same_len[i] + run_len;
                    return (end, Some((start, end, false)));
                }
            }
            (run_end, None)
        }
        Kind::Hash { .. } => (token.end, Some((token.start, token.end, false))),
    }
}

/// Upstream `escape_literal_hash_prefixes`: escape only block-start `#`
/// sequences that Telegram would read as headings; leave real headings,
/// inline references, code and math untouched.
pub fn escape_literal_hash_prefixes(text: &str) -> String {
    let index = Index::new(text);
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut pos = 0usize;
    while let Some(token) = next_token(text, pos, Mode::Hash) {
        let (next, span) = advance(text, &index, token);
        if let (Some((start, _, _)), Kind::Hash { hashes_start: hs, hashes_end: he }) =
            (span, token.kind)
        {
            out.push_str(&text[last..start]);
            out.push_str(&text[start..hs]);
            for _ in hs..he {
                out.push_str("\\#");
            }
            last = he;
        }
        pos = next;
    }
    out.push_str(&text[last..]);
    out
}

/// Upstream `_rich_separate_ordered_lists`, public for the parity tests.
pub fn rich_separate_ordered_lists(text: &str) -> String {
    let index = Index::new(text);
    let mut spans: Vec<(usize, usize, bool)> = Vec::new();
    let mut pos = 0usize;
    while let Some(token) = next_token(text, pos, Mode::Literal) {
        let (next, span) = advance(text, &index, token);
        if let Some(span) = span {
            spans.push(span);
        }
        pos = next;
    }

    let mut out = Vec::new();
    let mut state: Option<&str> = None; // None, "paragraph", "container"
    let mut offset = 0usize;
    let mut span_index = 0usize;
    for line in text.split('\n') {
        let start = offset;
        offset += line.len() + 1;
        while span_index < spans.len() && spans[span_index].1 <= start {
            span_index += 1;
        }
        if span_index < spans.len() && spans[span_index].0 < start {
            if spans[span_index].2 {
                state = None;
            }
        } else if line.trim().is_empty() {
            state = None;
        } else if state == Some("paragraph") && interrupting_ordered_item(line) {
            out.push("");
            state = Some("container");
        } else if container_line(line) {
            state = Some("container");
        } else if line.chars().next().is_some_and(char::is_whitespace) {
            // Indented continuation keeps the current block.
        } else if !thematic_break(line.trim()) {
            state = Some(state.unwrap_or("paragraph"));
        } else {
            state = None;
        }
        out.push(line);
    }
    out.join("\n")
}

fn interrupting_ordered_item(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut spaces = 0;
    while i < bytes.len() && bytes[i] == b' ' && spaces < 3 {
        i += 1;
        spaces += 1;
    }
    if i + 1 < bytes.len() && bytes[i] == b'1' && matches!(bytes[i + 1], b'.' | b')') {
        return false;
    }
    let mut digits = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() && digits < 9 {
        i += 1;
        digits += 1;
    }
    if digits == 0 || i >= bytes.len() || !matches!(bytes[i], b'.' | b')') {
        return false;
    }
    i += 1;
    if i >= bytes.len() || !is_hspace(bytes[i]) {
        return false;
    }
    while i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
    }
    i < bytes.len() && !text_char_is_space(line, i)
}

fn text_char_is_space(text: &str, pos: usize) -> bool {
    text[pos..].chars().next().is_some_and(char::is_whitespace)
}

fn container_line(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut spaces = 0;
    while i < bytes.len() && bytes[i] == b' ' && spaces < 3 {
        i += 1;
        spaces += 1;
    }
    if i < bytes.len() && bytes[i] == b'>' {
        return true;
    }
    if i + 1 < bytes.len() && matches!(bytes[i], b'-' | b'+' | b'*') && is_hspace(bytes[i + 1]) {
        return true;
    }
    let mut j = i;
    let mut digits = 0;
    while j < bytes.len() && bytes[j].is_ascii_digit() && digits < 9 {
        j += 1;
        digits += 1;
    }
    digits > 0
        && j + 1 < bytes.len()
        && matches!(bytes[j], b'.' | b')')
        && is_hspace(bytes[j + 1])
}

fn thematic_break(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut count = 0;
    while i < bytes.len() {
        if !matches!(bytes[i], b'-' | b'_' | b'*') {
            return false;
        }
        count += 1;
        i += 1;
        while i < bytes.len() && is_hspace(bytes[i]) {
            i += 1;
        }
    }
    count >= 3
}

fn fenced_region_end(text: &str, start: usize) -> Option<usize> {
    let after_opener = start + 3;
    let newline = text[after_opener..].find('\n')? + after_opener;
    let close = text[newline + 1..].find("```")? + newline + 1;
    Some(close + 3)
}

fn delimiter_cell(bytes: &[u8], i: &mut usize) -> bool {
    while *i < bytes.len() && is_hspace(bytes[*i]) {
        *i += 1;
    }
    if *i < bytes.len() && bytes[*i] == b':' {
        *i += 1;
    }
    let dashes = *i;
    while *i < bytes.len() && bytes[*i] == b'-' {
        *i += 1;
    }
    if *i == dashes {
        return false;
    }
    if *i < bytes.len() && bytes[*i] == b':' {
        *i += 1;
    }
    while *i < bytes.len() && is_hspace(bytes[*i]) {
        *i += 1;
    }
    true
}

fn table_delimiter(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'|' {
        i += 1;
    }
    if !delimiter_cell(bytes, &mut i) {
        return false;
    }
    let mut groups = 0;
    loop {
        if i >= bytes.len() || bytes[i] != b'|' {
            break;
        }
        let save = i;
        i += 1;
        if !delimiter_cell(bytes, &mut i) {
            i = save; // trailing pipe, not a cell separator
            break;
        }
        groups += 1;
    }
    if groups == 0 {
        return false;
    }
    if i < bytes.len() && bytes[i] == b'|' {
        i += 1;
    }
    while i < bytes.len() && is_hspace(bytes[i]) {
        i += 1;
    }
    true
}

fn table_region_end(text: &str, start: usize) -> Option<usize> {
    let header_end = text[start..].find('\n')? + start;
    if !text[start..header_end].contains('|') || header_end + 1 > text.len() {
        return None;
    }
    let delimiter_start = header_end + 1;
    let delimiter_end = text[delimiter_start..]
        .find('\n')
        .map_or(text.len(), |p| delimiter_start + p);
    if !table_delimiter(&text[delimiter_start..delimiter_end]) {
        return None;
    }
    let mut end = delimiter_end;
    while end < text.len() && text.as_bytes()[end] == b'\n' {
        let row_start = end + 1;
        let row_end = text[row_start..]
            .find('\n')
            .map_or(text.len(), |p| row_start + p);
        if !text[row_start..row_end].contains('|') {
            break;
        }
        end = row_end;
    }
    Some(end)
}

fn protected_regions(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 3 <= bytes.len() {
        if &bytes[i..i + 3] == b"```" {
            if let Some(end) = fenced_region_end(text, i) {
                out.push((i, end));
                i = end;
                continue;
            }
        }
        if (i == 0 || bytes[i - 1] == b'\n') && i + 1 < bytes.len() {
            if let Some(end) = table_region_end(text, i) {
                out.push((i, end));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn soft_breaks(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 16);
    for (i, c) in text.char_indices() {
        if c == '\n' {
            let before = i.checked_sub(1).and_then(|p| bytes.get(p));
            let after = bytes.get(i + 1);
            if before != Some(&b'\n') && after != Some(&b'\n') {
                out.push_str("  ");
            }
        }
        out.push(c);
    }
    out
}

/// Upstream `rich_normalize_linebreaks`: convert Markdown soft breaks to hard
/// breaks outside fenced code and GFM tables, with ordered-list separation.
pub fn rich_normalize_linebreaks(text: &str) -> String {
    if text.is_empty() || !text.contains('\n') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut pos = 0usize;
    for (start, end) in protected_regions(text) {
        out.push_str(&soft_breaks(&rich_separate_ordered_lists(&text[pos..start])));
        out.push_str(&text[start..end]);
        pos = end;
    }
    out.push_str(&soft_breaks(&rich_separate_ordered_lists(&text[pos..])));
    out
}

fn is_local_char(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'.'
                | b'!'
                | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'/'
                | b'='
                | b'?'
                | b'^'
                | b'_'
                | b'`'
                | b'{'
                | b'|'
                | b'}'
                | b'~'
                | b'-'
        )
}

fn domain_label(bytes: &[u8], i: &mut usize) -> bool {
    let start = *i;
    while *i < bytes.len()
        && (bytes[*i].is_ascii_alphanumeric() || bytes[*i] == b'-' || bytes[*i] == b'.')
    {
        *i += 1;
    }
    let end = *i;
    if end == start || end - start > 63 {
        return false;
    }
    if !bytes[start].is_ascii_alphanumeric() || !bytes[end - 1].is_ascii_alphanumeric() {
        return false;
    }
    bytes[start + 1..end - 1]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'-')
}

fn rich_email_domain(domain: &str) -> bool {
    let bytes = domain.as_bytes();
    let mut i = 0usize;
    if !domain_label(bytes, &mut i) {
        return false;
    }
    let mut dots = 0;
    while i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        dots += 1;
        if !domain_label(bytes, &mut i) {
            return false;
        }
    }
    dots > 0
}

/// Upstream `RICH_EMAIL_TOKEN_RE.search`: an email-shaped token anywhere in
/// the reply makes the adapter disable Telegram's invalid-entity detection.
pub fn has_rich_email_token(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'@' {
            continue;
        }
        let mut local = i;
        while local > 0 && is_local_char(bytes[local - 1]) {
            local -= 1;
        }
        if local < i && rich_email_domain(&text[i + 1..]) {
            return true;
        }
    }
    false
}
