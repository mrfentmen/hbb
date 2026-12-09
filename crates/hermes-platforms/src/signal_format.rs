//! Shared Signal formatting helpers (1:1 port of
//! `plugins/platforms/signal/signal_format.py` @ a6d60ed).
//!
//! Markdown becomes plain text plus Signal `bodyRanges` style strings of the
//! form `start:length:STYLE`, with positions in UTF-16 code units. Supported
//! styles: BOLD, ITALIC, STRIKETHROUGH, MONOSPACE. Fenced code is never
//! restyled; pipe tables outside fences are re-aligned into one MONOSPACE
//! range. No regex dependency is added: the six upstream patterns are
//! scanned directly over Unicode scalar values, which is also what makes the
//! code-point offsets and the UTF-16 conversion line up with the oracle.

use std::collections::HashMap;

/// Upstream `_TABLE_WIDTH`: phone-screen budget for aligned pipe tables.
const TABLE_WIDTH: usize = 40;
/// Upstream `markdown_tables._MIN_COL_WIDTH`.
const MIN_COL_WIDTH: usize = 3;

const BOLD: &str = "BOLD";
const ITALIC: &str = "ITALIC";
const STRIKETHROUGH: &str = "STRIKETHROUGH";
const MONOSPACE: &str = "MONOSPACE";

/// One regex match with its capture group 1 boundaries (code-point indices).
#[derive(Debug, Clone, Copy)]
struct Match {
    start: usize,
    end: usize,
    group_start: usize,
    group_end: usize,
}

type Style = (usize, usize, &'static str);
type CodeRange = (usize, usize, usize, usize);
type FullMatch = (usize, usize, usize, usize, &'static str);

fn push_range(out: &mut String, chars: &[char], start: usize, end: usize) {
    for &c in &chars[start..end] {
        out.push(c);
    }
}

fn range_string(chars: &[char], start: usize, end: usize) -> String {
    chars[start..end].iter().collect()
}

fn is_space(c: char) -> bool {
    c.is_whitespace()
}

fn trim_range(chars: &[char], mut start: usize, mut end: usize) -> (usize, usize) {
    while start < end && is_space(chars[start]) {
        start += 1;
    }
    while end > start && is_space(chars[end - 1]) {
        end -= 1;
    }
    (start, end)
}

fn utf16_len(chars: &[char]) -> usize {
    chars
        .iter()
        .map(|&c| if (c as u32) > 0xFFFF { 2 } else { 1 })
        .sum()
}

/// `re.sub(r"\n{3,}", "\n\n", text).strip()` — runs of 3+ newlines collapse
/// to two, then Unicode whitespace is trimmed from both ends.
fn normalize_input(input: &str) -> String {
    let mut out: Vec<char> = Vec::new();
    let mut pending = 0usize;
    for c in input.chars() {
        if c == '\n' {
            pending += 1;
            continue;
        }
        out.resize(out.len() + pending.min(2), '\n');
        pending = 0;
        out.push(c);
    }
    out.resize(out.len() + pending.min(2), '\n');
    out.into_iter().collect::<String>().trim().to_string()
}

/// Earliest close for `_FENCE_SPLIT_RE`'s nested backreference: a run of at
/// least `width` backticks. The whole run belongs to the fence.
fn fence_close(chars: &[char], from: usize, width: usize) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i] == '`' {
            let mut end = i + 1;
            while end < chars.len() && chars[end] == '`' {
                end += 1;
            }
            if end - i >= width {
                return Some(end);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    None
}

/// `_split_fenced`: `[prose, fenced, prose, ...]`.
fn fence_ranges(source: &[char]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut i = 0usize;
    while i < source.len() {
        if source[i] != '`' {
            i += 1;
            continue;
        }
        let mut run_end = i + 1;
        while run_end < source.len() && source[run_end] == '`' {
            run_end += 1;
        }
        let max_width = run_end - i;
        if max_width >= 3 {
            let mut matched = false;
            for width in (3..=max_width).rev() {
                if let Some(end) = fence_close(source, i + width, width) {
                    ranges.push((i, end));
                    i = end;
                    matched = true;
                    break;
                }
            }
            if matched {
                continue;
            }
        }
        i += 1;
    }
    ranges
}

fn split_fenced(source: &str) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut parts = Vec::new();
    let mut last = 0usize;
    for (start, end) in fence_ranges(&chars) {
        parts.push(range_string(&chars, last, start));
        parts.push(range_string(&chars, start, end));
        last = end;
    }
    parts.push(range_string(&chars, last, chars.len()));
    parts
}

/// `(?m)^([ \t]{0,3})[-*+]\s+` → `\1• ` on unfenced text.
fn replace_bullets(part: &str) -> String {
    let chars: Vec<char> = part.chars().collect();
    let len = chars.len();
    let mut out = String::new();
    let mut copied = 0usize;
    let mut i = 0usize;
    while i < len {
        let mut matched = false;
        if i == 0 || chars[i - 1] == '\n' {
            let mut max_spaces = 0usize;
            while max_spaces < 3
                && i + max_spaces < len
                && (chars[i + max_spaces] == ' ' || chars[i + max_spaces] == '\t')
            {
                max_spaces += 1;
            }
            let mut k = max_spaces;
            loop {
                if i + k < len
                    && matches!(chars[i + k], '-' | '*' | '+')
                    && i + k + 1 < len
                    && is_space(chars[i + k + 1])
                {
                    let mut j = i + k + 1;
                    while j < len && is_space(chars[j]) {
                        j += 1;
                    }
                    push_range(&mut out, &chars, copied, i);
                    push_range(&mut out, &chars, i, i + k);
                    out.push('•');
                    out.push(' ');
                    copied = j;
                    i = j;
                    matched = true;
                    break;
                }
                if k == 0 {
                    break;
                }
                k -= 1;
            }
        }
        if !matched {
            i += 1;
        }
    }
    push_range(&mut out, &chars, copied, len);
    out
}

fn normalize_bullet_markers(source: &str) -> String {
    let mut out = String::new();
    for (idx, part) in split_fenced(source).iter().enumerate() {
        if idx % 2 == 0 {
            out.push_str(&replace_bullets(part));
        } else {
            out.push_str(part);
        }
    }
    out
}

fn is_tag_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-')
}

/// `_CODE_BLOCK_RE`: opening run, optional language tag, optional newline,
/// lazy body, closing run of the same length not followed by a backtick.
/// Returns (match start, match end, body start, body end).
fn code_block_ranges(text: &[char]) -> Vec<CodeRange> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < text.len() {
        if text[i] != '`' {
            i += 1;
            continue;
        }
        let mut run_end = i + 1;
        while run_end < text.len() && text[run_end] == '`' {
            run_end += 1;
        }
        let max_width = run_end - i;
        if max_width < 3 {
            i += 1;
            continue;
        }
        let mut matched = false;
        for width in (3..=max_width).rev() {
            let mut pos = i + width;
            while pos < text.len() && is_tag_char(text[pos]) {
                pos += 1;
            }
            if pos < text.len() && text[pos] == '\n' {
                pos += 1;
            }
            let inner_start = pos;
            let mut scan = pos;
            while scan < text.len() {
                if text[scan] == '`' {
                    let mut end = scan + 1;
                    while end < text.len() && text[end] == '`' {
                        end += 1;
                    }
                    if end - scan >= width {
                        // The backreference consumes the final `width`
                        // backticks; any leading ticks of the run stay in the
                        // body, exactly as the lazy `.*?` leaves them.
                        // Upstream then applies `inner.rstrip("\n")`.
                        let mut inner_end = end - width;
                        while inner_end > inner_start && text[inner_end - 1] == '\n' {
                            inner_end -= 1;
                        }
                        out.push((i, end, inner_start, inner_end));
                        i = end;
                        matched = true;
                        break;
                    }
                    scan = end;
                } else {
                    scan += 1;
                }
            }
            if matched {
                break;
            }
        }
        if !matched {
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// agent.markdown_tables subset (needed for table fencing)
// ---------------------------------------------------------------------------

fn char_width(c: char) -> usize {
    let u = c as u32;
    if u == 0 || u < 32 || (0x7F..0xA0).contains(&u) {
        return 0;
    }
    if (0x0300..=0x036F).contains(&u)
        || (0x1AB0..=0x1AFF).contains(&u)
        || (0x1DC0..=0x1DFF).contains(&u)
        || (0x20D0..=0x20FF).contains(&u)
        || (0xFE00..=0xFE0F).contains(&u)
        || (0xFE20..=0xFE2F).contains(&u)
        || (0xE0100..=0xE01EF).contains(&u)
    {
        return 0;
    }
    if (0x1100..=0x115F).contains(&u)
        || (0x2329..=0x232A).contains(&u)
        || ((0x2E80..=0xA4CF).contains(&u) && u != 0x303F)
        || (0xAC00..=0xD7A3).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || (0xFE10..=0xFE19).contains(&u)
        || (0xFE30..=0xFE6F).contains(&u)
        || (0xFF00..=0xFF60).contains(&u)
        || (0xFFE0..=0xFFE6).contains(&u)
        || (0x1F300..=0x1FAFF).contains(&u)
        || (0x20000..=0x3FFFD).contains(&u)
    {
        return 2;
    }
    1
}

fn disp_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

fn is_space_at(row: &[char], pos: isize) -> bool {
    pos < 0 || pos as usize >= row.len() || is_space(row[pos as usize])
}

fn is_apostrophe(row: &[char], start: usize, end: usize) -> bool {
    if end - start != 1 || start == 0 {
        return false;
    }
    let prev = row[start - 1];
    if !prev.is_ascii() || !prev.is_ascii_alphabetic() {
        return false;
    }
    let rest = &row[end..];
    let tail_free = |count: usize| match rest.get(count).copied() {
        None => true,
        Some(c) => !c.is_ascii_alphabetic(),
    };
    let pair = rest.len() >= 2
        && matches!(
            (rest[0].to_ascii_lowercase(), rest[1].to_ascii_lowercase()),
            ('l', 'l') | ('r', 'e') | ('v', 'e')
        );
    if pair && tail_free(2) {
        return true;
    }
    if let Some(&c) = rest.first() {
        if matches!(c.to_ascii_lowercase(), 's' | 't' | 'd' | 'm') && tail_free(1) {
            return true;
        }
    }
    false
}

fn fills_cell(row: &[char], start: usize, end: usize) -> bool {
    let mut left = start;
    while left > 0 && is_space(row[left - 1]) {
        left -= 1;
    }
    let mut right = end;
    while right < row.len() && is_space(row[right]) {
        right += 1;
    }
    (left == 0 || (row[left - 1] == '|' && left < start))
        && (right == row.len() || (row[right] == '|' && right > end))
}

fn not_a_code_span(row: &[char], opener: usize, opener_end: usize, closing_end: usize) -> bool {
    let closer = closing_end - (opener_end - opener);
    is_apostrophe(row, opener, opener_end)
        || (is_space_at(row, opener_end as isize)
            && !is_space_at(row, opener as isize - 1)
            && opener > 0
            && row[opener - 1] != '|')
        || (is_space_at(row, closer as isize - 1) && !is_space_at(row, closing_end as isize))
        || (fills_cell(row, opener, opener_end) && fills_cell(row, closer, closing_end))
}

/// Split a GFM row on unescaped pipes outside matched inline-code spans.
fn split_table_row(row: &str) -> Vec<String> {
    let r: Vec<char> = row.chars().collect();
    let n = r.len();
    let mut next_run: HashMap<usize, usize> = HashMap::new();
    let mut matching_ends: HashMap<usize, usize> = HashMap::new();
    let mut scan = n;
    while scan > 0 {
        scan -= 1;
        if r[scan] != '`' {
            continue;
        }
        let end = scan + 1;
        while scan > 0 && r[scan] == '`' {
            scan -= 1;
        }
        let start = scan + 1;
        let width = end - start;
        if width > 1 {
            if let Some(&run_end) = next_run.get(&(width - 1)) {
                matching_ends.insert(start + 1, run_end);
            }
        }
        if let Some(&run_end) = next_run.get(&width) {
            matching_ends.insert(start, run_end);
        }
        next_run.insert(width, end);
    }

    let mut cell_edges = Vec::new();
    let mut i = 0usize;
    while i + 2 < n {
        if r[i] == ' ' && r[i + 1] == '|' && r[i + 2] == ' ' {
            cell_edges.push(i + 1);
            i += 3;
        } else {
            i += 1;
        }
    }

    let mut separators = Vec::new();
    let mut i = 0usize;
    while i < n {
        if r[i] == '\\' {
            let slash_start = i;
            while i < n && r[i] == '\\' {
                i += 1;
            }
            if (i - slash_start) % 2 == 1 && i < n {
                i += 1;
            }
            continue;
        }
        if r[i] == '`' {
            let mut end = i + 1;
            while end < n && r[end] == '`' {
                end += 1;
            }
            if let Some(&closing_end) = matching_ends.get(&i) {
                let edge = cell_edges
                    .iter()
                    .position(|&e| e >= end)
                    .unwrap_or(cell_edges.len());
                let within_cell =
                    edge == cell_edges.len() || cell_edges[edge] >= closing_end - (end - i);
                if within_cell || !not_a_code_span(&r, i, end, closing_end) {
                    i = closing_end;
                    continue;
                }
            }
            i = end;
            continue;
        }
        if r[i] == '|' {
            separators.push(i);
        }
        i += 1;
    }

    let mut start = 0usize;
    let mut end = n;
    if let Some(&first) = separators.first() {
        let (a, b) = trim_range(&r, 0, first);
        if a == b {
            start = first + 1;
        }
    }
    if let Some(&last) = separators.last() {
        let (a, b) = trim_range(&r, last + 1, n);
        if a == b {
            end = last;
        }
    }
    if start > end {
        return vec![String::new()];
    }
    let mut cells = Vec::new();
    let mut cell_start = start;
    for &sep in &separators {
        if start <= sep && sep < end {
            let (a, b) = trim_range(&r, cell_start, sep);
            cells.push(range_string(&r, a, b));
            cell_start = sep + 1;
        }
    }
    let (a, b) = trim_range(&r, cell_start, end);
    cells.push(range_string(&r, a, b));
    cells
}

fn is_divider_cell(cell: &str) -> bool {
    let c: Vec<char> = cell.chars().collect();
    let (mut start, mut end) = trim_range(&c, 0, c.len());
    if start < end && c[start] == ':' {
        start += 1;
    }
    if end > start && c[end - 1] == ':' {
        end -= 1;
    }
    end >= start + 3 && (start..end).all(|i| c[i] == '-')
}

fn is_table_divider(row: &str) -> bool {
    let cells = split_table_row(row);
    cells.len() > 1 && cells.iter().all(|c| is_divider_cell(c))
}

fn hard_break(word: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut bw = 0usize;
    for ch in word.chars() {
        let cw = char_width(ch).max(1);
        if bw + cw > width && !buf.is_empty() {
            out.push(std::mem::take(&mut buf));
            buf = ch.to_string();
            bw = cw;
        } else {
            buf.push(ch);
            bw += cw;
        }
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

fn wrap_to_width(text: &str, width: usize) -> Vec<String> {
    if width == 0 || text.is_empty() {
        return vec![text.to_string()];
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_w = 0usize;
    for word in words {
        let ww = disp_width(word);
        if current.is_empty() {
            if ww <= width {
                current = word.to_string();
                current_w = ww;
            } else {
                let pieces = hard_break(word, width);
                let last = pieces.last().cloned().unwrap_or_default();
                lines.extend(pieces[..pieces.len().saturating_sub(1)].iter().cloned());
                current = last;
                current_w = disp_width(&current);
            }
        } else if current_w + 1 + ww <= width {
            current.push(' ');
            current.push_str(word);
            current_w += 1 + ww;
        } else {
            lines.push(std::mem::take(&mut current));
            if ww <= width {
                current = word.to_string();
                current_w = ww;
            } else {
                let pieces = hard_break(word, width);
                let last = pieces.last().cloned().unwrap_or_default();
                lines.extend(pieces[..pieces.len().saturating_sub(1)].iter().cloned());
                current = last;
                current_w = disp_width(&current);
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn render_vertical(rows: &[Vec<String>], ncols: usize, available_width: usize) -> Vec<String> {
    if rows.is_empty() {
        return Vec::new();
    }
    let mut headers = rows[0].clone();
    headers.resize(ncols, String::new());
    let labels: Vec<String> = headers
        .iter()
        .enumerate()
        .map(|(i, h)| {
            if h.is_empty() {
                format!("Column {}", i + 1)
            } else {
                h.clone()
            }
        })
        .collect();
    let separator = "\u{2500}".repeat((available_width.saturating_sub(2)).clamp(20, 40));
    let cont_budget = (available_width.saturating_sub(2)).max(10);
    let mut out = Vec::new();
    for (ri, row) in rows.iter().skip(1).enumerate() {
        if ri > 0 {
            out.push(separator.clone());
        }
        for (ci, label) in labels.iter().enumerate() {
            let value = row.get(ci).cloned().unwrap_or_default();
            if value.is_empty() {
                out.push(format!("{label}:"));
                continue;
            }
            let first_budget = (available_width.saturating_sub(disp_width(label) + 2)).max(10);
            let wrapped = wrap_to_width(&value, first_budget);
            out.push(format!("{label}: {}", wrapped[0]));
            if wrapped.len() > 1 {
                let rest = wrapped[1..].join(" ");
                for line in wrap_to_width(&rest, cont_budget) {
                    if !line.trim().is_empty() {
                        out.push(format!("  {line}"));
                    }
                }
            }
        }
    }
    out
}

fn render_block(rows: &mut [Vec<String>], available_width: usize) -> Vec<String> {
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in rows.iter_mut() {
        row.resize(ncols, String::new());
    }
    let widths: Vec<usize> = (0..ncols)
        .map(|c| {
            rows.iter()
                .map(|r| disp_width(&r[c]))
                .max()
                .unwrap_or(0)
                .max(MIN_COL_WIDTH)
        })
        .collect();
    let horizontal = widths.iter().sum::<usize>() + 3 * ncols + 1;
    if horizontal > available_width.max(20) {
        return render_vertical(rows, ncols, available_width);
    }
    let row_line = |cells: &[String]| -> String {
        let padded: Vec<String> = cells
            .iter()
            .enumerate()
            .map(|(k, c)| {
                format!(
                    "{}{}",
                    c,
                    " ".repeat(widths[k].saturating_sub(disp_width(c)))
                )
            })
            .collect();
        format!("| {} |", padded.join(" | "))
    };
    let mut out = vec![row_line(&rows[0])];
    out.push(format!(
        "|{}|",
        widths
            .iter()
            .map(|w| "-".repeat(w + 2))
            .collect::<Vec<_>>()
            .join("|")
    ));
    for row in rows.iter().skip(1) {
        out.push(row_line(row));
    }
    out
}

fn realign_markdown_tables(text: &str, available_width: usize) -> String {
    if !text.contains('|') {
        return text.to_string();
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        if lines[i].contains('|') && i + 1 < lines.len() && is_table_divider(lines[i + 1]) {
            let header = split_table_row(lines[i]);
            let mut body = Vec::new();
            let mut j = i + 2;
            while j < lines.len() && lines[j].contains('|') && !lines[j].trim().is_empty() {
                if !is_table_divider(lines[j]) {
                    body.push(split_table_row(lines[j]));
                }
                j += 1;
            }
            if header.iter().any(|c| !c.is_empty()) || !body.is_empty() {
                let mut rows = vec![header];
                rows.extend(body);
                out.extend(render_block(&mut rows, available_width));
                i = j;
                continue;
            }
        }
        out.push(lines[i].to_string());
        i += 1;
    }
    out.join("\n")
}

fn fence_unfenced_tables(text: &str) -> String {
    if !text.contains('|') {
        return text.to_string();
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        if lines[i].contains('|') && i + 1 < lines.len() && is_table_divider(lines[i + 1]) {
            let mut j = i + 2;
            while j < lines.len() && lines[j].contains('|') && !lines[j].trim().is_empty() {
                j += 1;
            }
            out.push("```".to_string());
            out.push(realign_markdown_tables(
                &lines[i..j].join("\n"),
                TABLE_WIDTH,
            ));
            out.push("```".to_string());
            i = j;
            continue;
        }
        out.push(lines[i].to_string());
        i += 1;
    }
    out.join("\n")
}

fn fence_tables(source: &str) -> String {
    let mut out = String::new();
    for (idx, part) in split_fenced(source).iter().enumerate() {
        if idx % 2 == 0 {
            out.push_str(&fence_unfenced_tables(part));
        } else {
            out.push_str(part);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Heading and inline passes
// ---------------------------------------------------------------------------

/// `^#{1,6}\s+` in MULTILINE mode, with `\s+` free to cross newlines.
fn heading_ranges(text: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < text.len() {
        let at_line_start = i == 0 || text[i - 1] == '\n';
        if at_line_start && text[i] == '#' {
            let mut hashes = 1usize;
            while hashes < 6 && i + hashes < text.len() && text[i + hashes] == '#' {
                hashes += 1;
            }
            let mut me = i + hashes;
            if me < text.len() && is_space(text[me]) {
                while me < text.len() && is_space(text[me]) {
                    me += 1;
                }
                out.push((i, me));
                i = me;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// `_adjust` / `_adjust_heading`: subtract marker removals ending before pos.
fn adjust(removals: &[(usize, usize)], pos: usize) -> usize {
    let mut shift = 0usize;
    for &(r_pos, r_len) in removals {
        if r_pos >= pos {
            break;
        }
        shift += r_len.min(pos - r_pos);
    }
    pos - shift
}

fn match_inline_code(chars: &[char], gs: usize, ge: usize) -> Vec<Match> {
    let mut out = Vec::new();
    let mut i = gs;
    while i < ge {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let mut matched = false;
        while j < ge {
            if chars[j] == '\n' {
                break;
            }
            if chars[j] == '`' && j > i + 1 {
                out.push(Match {
                    start: i,
                    end: j + 1,
                    group_start: i + 1,
                    group_end: j,
                });
                i = j + 1;
                matched = true;
                break;
            }
            j += 1;
        }
        if !matched {
            i += 1;
        }
    }
    out
}

/// `\*\*(.+?)\*\*`, `__(.+?)__` and `~~(.+?)~~`: DOTALL marker pairs.
fn match_double(chars: &[char], gs: usize, ge: usize, marker: char) -> Vec<Match> {
    let mut out = Vec::new();
    let mut i = gs;
    while i + 1 < ge {
        if chars[i] != marker || chars[i + 1] != marker {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        let mut matched = false;
        while j + 1 < ge {
            if j > i + 2 && chars[j] == marker && chars[j + 1] == marker {
                out.push(Match {
                    start: i,
                    end: j + 2,
                    group_start: i + 2,
                    group_end: j,
                });
                i = j + 2;
                matched = true;
                break;
            }
            j += 1;
        }
        if !matched {
            i += 1;
        }
    }
    out
}

fn match_italic_star(chars: &[char], gs: usize, ge: usize) -> Vec<Match> {
    let mut out = Vec::new();
    let mut i = gs;
    while i < ge {
        if chars[i] != '*' || (i > 0 && chars[i - 1] == '*') {
            i += 1;
            continue;
        }
        if i + 1 >= ge || chars[i + 1] == '*' || chars[i + 1] == ' ' || chars[i + 1] == '\n' {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        let mut matched = false;
        while j < ge {
            if chars[j] == '\n' {
                break;
            }
            if chars[j] == '*' && chars[j - 1] != '*' && (j + 1 >= ge || chars[j + 1] != '*') {
                out.push(Match {
                    start: i,
                    end: j + 1,
                    group_start: i + 1,
                    group_end: j,
                });
                i = j + 1;
                matched = true;
                break;
            }
            j += 1;
        }
        if !matched {
            i += 1;
        }
    }
    out
}

fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

fn match_italic_underscore(chars: &[char], gs: usize, ge: usize) -> Vec<Match> {
    let mut out = Vec::new();
    let mut i = gs;
    while i < ge {
        if chars[i] != '_' || (i > 0 && is_word(chars[i - 1])) {
            i += 1;
            continue;
        }
        if i + 1 >= ge || chars[i + 1] == '_' || chars[i + 1] == '\n' {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        let mut matched = false;
        while j < ge {
            if chars[j] == '\n' {
                break;
            }
            if chars[j] == '_' && chars[j - 1] != '_' && (j + 1 >= ge || !is_word(chars[j + 1])) {
                out.push(Match {
                    start: i,
                    end: j + 1,
                    group_start: i + 1,
                    group_end: j,
                });
                i = j + 1;
                matched = true;
                break;
            }
            j += 1;
        }
        if !matched {
            i += 1;
        }
    }
    out
}

fn bold_star(chars: &[char], gs: usize, ge: usize) -> Vec<Match> {
    match_double(chars, gs, ge, '*')
}

fn bold_underscore(chars: &[char], gs: usize, ge: usize) -> Vec<Match> {
    match_double(chars, gs, ge, '_')
}

fn strike_through(chars: &[char], gs: usize, ge: usize) -> Vec<Match> {
    match_double(chars, gs, ge, '~')
}

type InlineFinder = fn(&[char], usize, usize) -> Vec<Match>;
type InlinePattern = (&'static str, InlineFinder);

/// `_INLINE_PATTERNS`, in upstream precedence order: first match wins, spans
/// never nest.
const INLINE_PATTERNS: [InlinePattern; 6] = [
    (MONOSPACE, match_inline_code),
    (BOLD, bold_star),
    (BOLD, bold_underscore),
    (STRIKETHROUGH, strike_through),
    (ITALIC, match_italic_star),
    (ITALIC, match_italic_underscore),
];

/// Markdown → (plain text, `start:length:STYLE` strings).
pub fn markdown_to_signal(text: &str) -> (String, Vec<String>) {
    let prepared = fence_tables(&normalize_bullet_markers(&normalize_input(text)));
    let mut chars: Vec<char> = prepared.chars().collect();

    let mut styles: Vec<Style> = Vec::new();
    let mut code_blocks: Vec<(usize, usize)> = Vec::new();
    let mut unwrapped = String::new();
    let mut last = 0usize;
    for (start, end, inner_start, inner_end) in code_block_ranges(&chars) {
        push_range(&mut unwrapped, &chars, last, start);
        let inner_len = inner_end - inner_start;
        styles.push((unwrapped.chars().count(), inner_len, MONOSPACE));
        let block_start = unwrapped.chars().count();
        code_blocks.push((block_start, block_start + inner_len));
        push_range(&mut unwrapped, &chars, inner_start, inner_end);
        last = end;
    }
    push_range(&mut unwrapped, &chars, last, chars.len());
    chars = unwrapped.chars().collect();

    let mut new_text = String::new();
    let mut new_len = 0usize;
    let mut last_end = 0usize;
    let mut heading_removals: Vec<(usize, usize)> = Vec::new();
    let mut heading_styles: Vec<Style> = Vec::new();
    for (ms, me) in heading_ranges(&chars) {
        if code_blocks.iter().any(|&(cs, ce)| cs <= ms && ms < ce) {
            continue;
        }
        push_range(&mut new_text, &chars, last_end, ms);
        new_len += ms - last_end;
        let eol = (me..chars.len())
            .find(|&k| chars[k] == '\n')
            .unwrap_or(chars.len());
        let heading_len = eol - me;
        heading_styles.push((new_len, heading_len, BOLD));
        push_range(&mut new_text, &chars, me, eol);
        new_len += heading_len;
        heading_removals.push((ms, me - ms));
        last_end = eol;
    }

    if !heading_removals.is_empty() {
        let mut merged = new_text;
        push_range(&mut merged, &chars, last_end, chars.len());
        chars = merged.chars().collect();
        code_blocks = code_blocks
            .into_iter()
            .map(|(s, e)| (adjust(&heading_removals, s), adjust(&heading_removals, e)))
            .collect();
        let mut prior = Vec::new();
        for (start, length, style) in styles {
            if style == MONOSPACE {
                let new_start = adjust(&heading_removals, start);
                let new_end = adjust(&heading_removals, start + length);
                prior.push((new_start, new_end - new_start, style));
            }
        }
        styles = prior;
        styles.extend(heading_styles);
    } else {
        styles.extend(heading_styles);
    }

    // Scan inline markers only in the gaps between code blocks: a marker in
    // code must not open a match that swallows a real pair in later prose.
    let mut occupied: Vec<(usize, usize)> = code_blocks.clone();
    let mut sorted_blocks = code_blocks.clone();
    sorted_blocks.sort();
    let mut bounds = vec![0usize];
    for (start, end) in sorted_blocks {
        bounds.push(start);
        bounds.push(end);
    }
    bounds.push(chars.len());
    let mut gaps = Vec::new();
    let mut k = 0usize;
    while k + 1 < bounds.len() {
        if bounds[k] < bounds[k + 1] {
            gaps.push((bounds[k], bounds[k + 1]));
        }
        k += 2;
    }

    let mut all_matches: Vec<FullMatch> = Vec::new();
    for (style, finder) in INLINE_PATTERNS {
        for &(gs, ge) in &gaps {
            for m in finder(&chars, gs, ge) {
                if !occupied.iter().any(|&(os, oe)| m.start < oe && m.end > os) {
                    all_matches.push((m.start, m.end, m.group_start, m.group_end, style));
                    occupied.push((m.start, m.end));
                }
            }
        }
    }
    all_matches.sort();

    let mut result = String::new();
    let mut result_len = 0usize;
    let mut last_end = 0usize;
    let mut removals: Vec<(usize, usize)> = Vec::new();
    let mut inline_styles: Vec<Style> = Vec::new();
    for (ms, me, g1s, g1e, style) in all_matches {
        if g1s > ms {
            removals.push((ms, g1s - ms));
        }
        if me > g1e {
            removals.push((g1e, me - g1e));
        }
        push_range(&mut result, &chars, last_end, ms);
        result_len += ms - last_end;
        inline_styles.push((result_len, g1e - g1s, style));
        push_range(&mut result, &chars, g1s, g1e);
        result_len += g1e - g1s;
        last_end = me;
    }
    removals.sort();

    let mut adjusted_prior = Vec::new();
    for (start, length, style) in styles {
        let new_start = adjust(&removals, start);
        let new_end = adjust(&removals, start + length);
        if new_end > new_start {
            adjusted_prior.push((new_start, new_end - new_start, style));
        }
    }
    push_range(&mut result, &chars, last_end, chars.len());

    let result_chars: Vec<char> = result.chars().collect();
    let mut combined = adjusted_prior;
    combined.extend(inline_styles);
    combined.sort();
    let mut style_strings = Vec::new();
    for (cp_start, cp_len, style_type) in combined {
        if cp_start + cp_len <= result_chars.len() {
            let u16_start = utf16_len(&result_chars[..cp_start]);
            let u16_len = utf16_len(&result_chars[cp_start..cp_start + cp_len]);
            style_strings.push(format!("{u16_start}:{u16_len}:{style_type}"));
        }
    }
    (result, style_strings)
}
