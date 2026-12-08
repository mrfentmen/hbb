//! One-pass code-region scan for rich Telegram messages (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/rich_code_regions.py`. Callers rewrite prose (currency
//! `$` escapes, unrenderable links, LaTeX macros) but must leave code verbatim: CommonMark has
//! no backslash escapes in code. Regions are sorted, disjoint half-open byte ranges. Backtick
//! runs are indexed once by width and paired with a binary search, so a 32 KB line of unmatched
//! runs cannot rescan to the end of the line from every run (#151725).
//!
//! Divergence: Python character offsets become UTF-8 byte offsets; syntax is ASCII, so slices
//! still land on character boundaries. Python's `\d` matches Unicode digits in list markers;
//! this port only accepts ASCII digits. A malformed HTML close tag without a trailing `>` is
//! ignored instead of raising.

use std::collections::HashMap;

/// Half-open byte span of code in the original text.
pub type Span = (usize, usize);

#[derive(Debug, Clone, Copy)]
struct Fence {
    ch: u8,
    width: usize,
    /// Byte offset of the run inside its line.
    start: usize,
}

fn is_hspace(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

fn line_spans(text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut start = 0;
    for (i, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            spans.push((start, i));
            start = i + 1;
        }
    }
    spans.push((start, text.len()));
    spans
}

/// End of `_BLOCK_PREFIX`: leading horizontal space plus any quote/list markers.
fn block_prefix_end(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() && is_hspace(bytes[pos]) {
        pos += 1;
    }
    let mut end = pos;
    loop {
        match bytes.get(pos).copied() {
            Some(b'>') => {
                pos += 1;
                while pos < bytes.len() && is_hspace(bytes[pos]) {
                    pos += 1;
                }
                end = pos;
            }
            Some(b'-' | b'+' | b'*') => {
                let mut next = pos + 1;
                if next >= bytes.len() || !is_hspace(bytes[next]) {
                    break;
                }
                while next < bytes.len() && is_hspace(bytes[next]) {
                    next += 1;
                }
                pos = next;
                end = pos;
            }
            Some(byte) if byte.is_ascii_digit() => {
                let mut next = pos;
                while next < bytes.len() && bytes[next].is_ascii_digit() {
                    next += 1;
                }
                if next + 1 >= bytes.len()
                    || !matches!(bytes[next], b'.' | b')')
                    || !is_hspace(bytes[next + 1])
                {
                    break;
                }
                next += 2;
                while next < bytes.len() && is_hspace(bytes[next]) {
                    next += 1;
                }
                pos = next;
                end = pos;
            }
            _ => break,
        }
    }
    end
}

fn fence_at(line: &str, closing: bool) -> Option<Fence> {
    let start = block_prefix_end(line);
    let bytes = line.as_bytes();
    let ch = *bytes.get(start)?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let mut width = 1;
    while start + width < bytes.len() && bytes[start + width] == ch {
        width += 1;
    }
    if width < 3 {
        return None;
    }
    let mut pos = start + width;
    if closing {
        while pos < bytes.len() && is_hspace(bytes[pos]) {
            pos += 1;
        }
        if pos < bytes.len() && bytes[pos] == b'\r' {
            pos += 1;
        }
        if pos != bytes.len() {
            return None;
        }
    } else if ch == b'`' && line[pos..].contains('`') {
        // `(?![^`\n]*`)`: a backtick fence cannot have another run on the same line.
        return None;
    }
    Some(Fence {
        ch,
        width,
        start,
    })
}

fn fence_open(line: &str) -> Option<Fence> {
    fence_at(line, false)
}

fn fence_close(line: &str) -> Option<Fence> {
    fence_at(line, true)
}

/// A lead-in fence is a backtick run ending its line after at most an info word. The caller
/// still has to check that some later line closes it; an unclosed run is literal prose.
fn leadin_fence(line: &str) -> Option<Fence> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'`' && bytes[i + 1] == b'`' && bytes[i + 2] == b'`' {
            let start = i;
            let mut end = i;
            while end < bytes.len() && bytes[end] == b'`' {
                end += 1;
            }
            let width = end - start;
            if line[..start].contains("```") {
                return None;
            }
            while end < bytes.len() {
                let ch = line[end..].chars().next().expect("byte boundary");
                if ch == '`' || ch.is_whitespace() {
                    break;
                }
                end += ch.len_utf8();
            }
            while end < bytes.len() && is_hspace(bytes[end]) {
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b'\r' {
                end += 1;
            }
            if end == bytes.len() {
                return Some(Fence {
                    ch: b'`',
                    width,
                    start,
                });
            }
            return None;
        }
        i += 1;
    }
    None
}

fn widest_backtick_closer_after(text: &str, lines: &[Span]) -> Vec<usize> {
    let mut widest = 0;
    let mut after = vec![0; lines.len()];
    for i in (0..lines.len()).rev() {
        after[i] = widest;
        let (start, end) = lines[i];
        if let Some(close) = fence_close(&text[start..end]).filter(|close| close.ch == b'`') {
            widest = widest.max(close.width);
        }
    }
    after
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn indented(line: &str) -> bool {
    let bytes = line.as_bytes();
    if bytes.len() >= 4 && bytes[..4] == [b' ', b' ', b' ', b' '] {
        return true;
    }
    let mut spaces = 0;
    while spaces < 3 && spaces < bytes.len() && bytes[spaces] == b' ' {
        spaces += 1;
    }
    spaces < bytes.len() && bytes[spaces] == b'\t'
}

fn list_item(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() && is_hspace(bytes[pos]) {
        pos += 1;
    }
    match bytes.get(pos).copied() {
        Some(b'-' | b'+' | b'*') => bytes.get(pos + 1).is_some_and(|b| is_hspace(*b)),
        Some(byte) if byte.is_ascii_digit() => {
            let mut next = pos;
            while next < bytes.len() && bytes[next].is_ascii_digit() {
                next += 1;
            }
            next + 1 < bytes.len()
                && matches!(bytes[next], b'.' | b')')
                && is_hspace(bytes[next + 1])
        }
        _ => false,
    }
}

fn block_regions(text: &str) -> Vec<Span> {
    let lines = line_spans(text);
    let mut regions = Vec::new();
    let mut fence: Option<Fence> = None;
    let mut indented_start = None;
    let mut prev_blank = true;
    let mut in_list = false;
    let mut closer_after: Option<Vec<usize>> = None;

    for (i, &(start, end)) in lines.iter().enumerate() {
        let line = &text[start..end];
        if let Some(open) = fence {
            let closes = fence_close(line);
            if closes.is_some_and(|close| close.ch == open.ch && close.width >= open.width) {
                regions.push((open.start, end));
                fence = None;
                prev_blank = false;
            }
            continue;
        }

        let blank = is_blank(line);
        if let Some(from) = indented_start.filter(|_| !blank && !indented(line)) {
            regions.push((from, start.saturating_sub(1)));
            indented_start = None;
        }

        let mut opened = fence_open(line);
        if let Some(lead) = opened.is_none().then(|| leadin_fence(line)).flatten() {
            let after =
                closer_after.get_or_insert_with(|| widest_backtick_closer_after(text, &lines));
            if after[i] >= lead.width {
                opened = Some(lead);
            }
        }
        if let Some(open) = opened.filter(|_| indented_start.is_none()) {
            fence = Some(Fence {
                start: start + open.start,
                ..open
            });
            continue;
        }

        if indented_start.is_none() && !blank && prev_blank && !in_list && indented(line) {
            indented_start = Some(start);
        } else if !blank && indented_start.is_none() {
            in_list = list_item(line)
                || (in_list
                    && line
                        .as_bytes()
                        .first()
                        .is_some_and(|byte| is_hspace(*byte)));
        }
        prev_blank = blank;
    }

    if let Some(open) = fence {
        regions.push((open.start, text.len()));
    } else if let Some(from) = indented_start {
        regions.push((from, text.len()));
    }
    regions
}

fn tag_at(bytes: &[u8], pos: usize, end: usize, name: &[u8]) -> bool {
    pos + name.len() <= end && bytes[pos..pos + name.len()].eq_ignore_ascii_case(name)
}

/// Starts at `<`; returns the byte after `>` and the lower-case tag name.
fn html_open_at(bytes: &[u8], start: usize, end: usize) -> Option<(usize, &'static str)> {
    if bytes.get(start) != Some(&b'<') {
        return None;
    }
    let pos = start + 1;
    for name in [(&b"pre"[..], "pre"), (&b"code"[..], "code")] {
        if !tag_at(bytes, pos, end, name.0) {
            continue;
        }
        let after = pos + name.0.len();
        let next = *bytes.get(after)?;
        if next.is_ascii_alphanumeric() || next == b'_' || next >= 0x80 {
            continue; // no word boundary after the tag name
        }
        let mut i = after;
        while i < end && !matches!(bytes[i], b'<' | b'>' | b'\n') {
            i += 1;
        }
        if i < end && bytes[i] == b'>' {
            return Some((i + 1, name.1));
        }
    }
    None
}

/// Starts at `<` of a close tag; returns the start and the lower-case tag name.
fn html_close_at(bytes: &[u8], start: usize, end: usize) -> Option<(usize, &'static str)> {
    if bytes.get(start) != Some(&b'<') || bytes.get(start + 1) != Some(&b'/') {
        return None;
    }
    let pos = start + 1;
    for name in [(&b"pre"[..], "pre"), (&b"code"[..], "code")] {
        if !tag_at(bytes, pos + 1, end, name.0) {
            continue;
        }
        let mut i = pos + 1 + name.0.len();
        while i < end && is_hspace(bytes[i]) {
            i += 1;
        }
        if i < end && bytes[i] == b'>' {
            return Some((start, name.1));
        }
    }
    None
}

fn inline_regions(text: &str, lo: usize, hi: usize, html: bool) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut runs = Vec::new();
    let mut i = lo;
    while i < hi {
        if bytes[i] == b'`' {
            let start = i;
            while i < hi && bytes[i] == b'`' {
                i += 1;
            }
            runs.push((start, i));
        } else {
            i += 1;
        }
    }

    let mut by_width: HashMap<usize, Vec<usize>> = HashMap::new();
    for (k, &(start, end)) in runs.iter().enumerate() {
        by_width.entry(end - start).or_default().push(k);
    }

    let mut blanks = Vec::new();
    i = lo;
    while i < hi {
        if bytes[i] == b'\n' {
            let mut next = i + 1;
            while next < hi && is_hspace(bytes[next]) {
                next += 1;
            }
            if next < hi && bytes[next] == b'\n' {
                blanks.push(i);
                i = next; // re.finditer does not overlap matches
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }

    let mut closes: HashMap<&'static str, Vec<usize>> = HashMap::new();
    i = lo;
    while i < hi {
        if let Some((start, name)) = html_close_at(bytes, i, hi) {
            closes.entry(name).or_default().push(start);
            i = start + 1;
            continue;
        }
        i += 1;
    }

    let mut opens = Vec::new();
    if html {
        i = lo;
        while i < hi {
            if let Some((end, name)) = html_open_at(bytes, i, hi) {
                opens.push((i, end, name));
                i = end;
                continue;
            }
            i += 1;
        }
    }

    let mut regions = Vec::new();
    let (mut pos, mut k, mut h) = (lo, 0, 0);
    while k < runs.len() || h < opens.len() {
        if h < opens.len() && (k == runs.len() || opens[h].0 < runs[k].0) {
            let (start, open_end, name) = opens[h];
            h += 1;
            if start < pos {
                continue;
            }
            let ends = closes.get(name).map(Vec::as_slice).unwrap_or(&[]);
            let j = ends.partition_point(|close| *close < open_end);
            if j < ends.len() {
                let close = ends[j];
                if let Some(relative) = text[close..].find('>') {
                    let end = close + relative + 1;
                    regions.push((start, end));
                    pos = end;
                }
            }
            continue;
        }

        let (start, run_end) = runs[k];
        k += 1;
        if start < pos {
            continue;
        }
        let same = &by_width[&(run_end - start)];
        let j = same.partition_point(|idx| *idx < k);
        if j == same.len() {
            continue;
        }
        let close_idx = same[j];
        let (close_start, close_end) = runs[close_idx];
        let b = blanks.partition_point(|blank| *blank < run_end);
        if b < blanks.len() && blanks[b] < close_start {
            continue; // a code span ends with its paragraph
        }
        regions.push((start, close_end));
        pos = close_end;
        k = close_idx + 1;
    }
    regions
}

/// Sorted, disjoint spans of `text` that are code. `html = false` leaves `<pre>`/`<code>`
/// elements out, for callers that are themselves looking for HTML tags.
pub fn rich_code_regions(text: &str, html: bool) -> Vec<Span> {
    let mut regions = Vec::new();
    let mut pos = 0;
    for (start, end) in block_regions(text)
        .into_iter()
        .chain(std::iter::once((text.len(), text.len())))
    {
        regions.extend(inline_regions(text, pos, start, html));
        if end > start {
            regions.push((start, end));
        }
        pos = end;
    }
    regions
}

/// `text` with `transform` applied between code regions; code stays verbatim.
pub fn map_outside_code<F>(text: &str, html: bool, transform: F) -> String
where
    F: Fn(&str) -> String,
{
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    for (start, end) in rich_code_regions(text, html) {
        let prose = if start > pos { &text[pos..start] } else { "" };
        out.push_str(&transform(prose));
        out.push_str(&text[start..end]);
        pos = end;
    }
    out.push_str(&transform(&text[pos..]));
    out
}

/// `text` with Markdown code removed. `<pre>`/`<code>` elements are kept.
pub fn strip_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    for (start, end) in rich_code_regions(text, false) {
        if start > pos {
            out.push_str(&text[pos..start]);
        }
        pos = end;
    }
    out.push_str(&text[pos..]);
    out
}
