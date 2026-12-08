//! Port of `plugins/platforms/telegram/rich_parts.py` @ `a6d60ed` (the
//! `sendRichMessage`-sized splitting core).
//!
//! Upstream splits an oversized rich-eligible Telegram message on blank-line
//! block boundaries. A fence, a `<details>` element and a pipe table are
//! atomic: no part ends inside one. A single block larger than the cap is
//! split on line boundaries, with the fence closed/reopened (marker and info
//! string preserved), the table header repeated, and a `<details>` head
//! (`<summary>`) reopened on each part. Parts re-join into the original
//! message with the same blank-line separator.
//!
//! Lengths are Unicode scalar counts, matching Python `len()` on `str`, not
//! UTF-8 byte counts. `splitlines()`'s newline set is reproduced too.
//!
//! Divergence: the upstream module's async, adapter-coupled delivery half
//! (`send_rich_parts`, `edit_rich_parts`, `resume_rich_parts`, retry/partial
//! accounting) stays with the gateway send seam. This crate owns no
//! `SendResult` or async transport contract, and RULES § "No mock code"
//! forbids inventing one here; [`fitting_parts`] takes the real cap and the
//! caller's real sent-markdown check as arguments instead.

const BLOCK_SEPARATOR: &str = "\n\n";
const DETAILS_REOPEN_SUFFIX: &str = "\n\n\n\n</details>";
const DETAILS_CLOSE_TAG: &str = "</details>";
const DETAILS_OPEN: &str = "<details";
const DETAILS_CLOSE: &str = "</details";
const SUMMARY_CLOSE: &str = "</summary";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Fence,
    Details,
    Table,
    Paragraph,
}

#[derive(Debug)]
struct Block {
    kind: Kind,
    lines: Vec<String>,
}

fn char_len(text: &str) -> usize {
    text.chars().count()
}

fn take_chars(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// Python `str.splitlines()`: every Unicode line boundary ends a line, and a
/// trailing terminator does not create an extra empty line.
fn split_lines(content: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = content.chars().peekable();
    while let Some(ch) = chars.next() {
        if matches!(
            ch,
            '\n' | '\r'
                | '\u{000b}'
                | '\u{000c}'
                | '\u{001c}'
                | '\u{001d}'
                | '\u{001e}'
                | '\u{0085}'
                | '\u{2028}'
                | '\u{2029}'
        ) {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            lines.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Byte length of an ASCII-case-insensitive match of `needle` at `text[0..]`.
fn ci_prefix_len(text: &str, needle: &str) -> Option<usize> {
    let mut used = 0;
    for expected in needle.chars() {
        let ch = text[used..].chars().next()?;
        if !ch.eq_ignore_ascii_case(&expected) {
            return None;
        }
        used += ch.len_utf8();
    }
    Some(used)
}

/// Byte offsets of every ASCII-case-insensitive occurrence of `needle`.
fn ci_offsets(text: &str, needle: &str) -> Vec<usize> {
    let first = needle.as_bytes()[0];
    let mut out = Vec::new();
    for (index, byte) in text.as_bytes().iter().enumerate() {
        if (*byte).eq_ignore_ascii_case(&first) && ci_prefix_len(&text[index..], needle).is_some() {
            out.push(index);
        }
    }
    out
}

/// Byte index just past `</tag\s*>` at `at`, when it is there.
fn ci_close_end(text: &str, at: usize, tag: &str) -> Option<usize> {
    let mut end = at + tag.len();
    let mut whitespace = 0;
    for (offset, ch) in text[end..].char_indices() {
        if !ch.is_whitespace() {
            break;
        }
        whitespace = offset + ch.len_utf8();
    }
    end += whitespace;
    if text[end..].starts_with('>') {
        Some(end + 1)
    } else {
        None
    }
}

/// `re.findall(r"<details\b", …)` count: `<details` followed by a non-word
/// character (or end of line).
fn details_open_count(text: &str) -> usize {
    ci_offsets(text, DETAILS_OPEN)
        .into_iter()
        .filter(|&at| {
            let rest = &text[at + DETAILS_OPEN.len()..];
            rest.chars()
                .next()
                .is_none_or(|ch| !(ch.is_alphanumeric() || ch == '_'))
        })
        .count()
}

/// `re.findall(r"</details\s*>", …)` count.
fn details_close_count(text: &str) -> usize {
    ci_offsets(text, DETAILS_CLOSE)
        .into_iter()
        .filter(|&at| ci_close_end(text, at, DETAILS_CLOSE).is_some())
        .count()
}

/// `re.search(r"</summary\s*>", …)` — byte index just past the whole match.
fn summary_end(text: &str) -> Option<usize> {
    ci_offsets(text, SUMMARY_CLOSE)
        .into_iter()
        .find_map(|at| ci_close_end(text, at, SUMMARY_CLOSE))
}

fn starts_details(line: &str) -> bool {
    line.trim_start().to_ascii_lowercase().starts_with(DETAILS_OPEN)
}

fn is_table_row(line: &str) -> bool {
    line.trim_start().starts_with('|')
}

/// `TABLE_SEPARATOR_RE`: `^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*){1,}\|?\s*$`.
fn is_table_separator(line: &str) -> bool {
    fn cell(chars: &[char], at: &mut usize) -> bool {
        if chars.get(*at) == Some(&':') {
            *at += 1;
        }
        let start = *at;
        while chars.get(*at) == Some(&'-') {
            *at += 1;
        }
        if *at == start {
            return false;
        }
        if chars.get(*at) == Some(&':') {
            *at += 1;
        }
        true
    }
    let chars: Vec<char> = line.chars().collect();
    let mut at = 0;
    while chars.get(at).is_some_and(|ch| ch.is_whitespace()) {
        at += 1;
    }
    if chars.get(at) == Some(&'|') {
        at += 1;
    }
    while chars.get(at).is_some_and(|ch| ch.is_whitespace()) {
        at += 1;
    }
    if !cell(&chars, &mut at) {
        return false;
    }
    while chars.get(at).is_some_and(|ch| ch.is_whitespace()) {
        at += 1;
    }
    let mut columns = 0;
    while chars.get(at) == Some(&'|') {
        at += 1;
        while chars.get(at).is_some_and(|ch| ch.is_whitespace()) {
            at += 1;
        }
        if !cell(&chars, &mut at) {
            return false;
        }
        while chars.get(at).is_some_and(|ch| ch.is_whitespace()) {
            at += 1;
        }
        columns += 1;
    }
    if columns == 0 {
        return false;
    }
    if chars.get(at) == Some(&'|') {
        at += 1;
    }
    while chars.get(at).is_some_and(|ch| ch.is_whitespace()) {
        at += 1;
    }
    at == chars.len()
}

fn starts_table(lines: &[String], index: usize) -> bool {
    is_table_row(&lines[index])
        || (lines[index].contains('|')
            && index + 1 < lines.len()
            && is_table_separator(&lines[index + 1]))
}

/// `fence_opener(line)`: the full opening fence run, including a container
/// prefix (`>`, list item) as the upstream literal-region scanner accepts.
fn fence_opener(line: &str) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut at = 0;
    while matches!(chars.get(at), Some(' ') | Some('\t')) {
        at += 1;
    }
    loop {
        if chars.get(at) == Some(&'>') {
            at += 1;
            while matches!(chars.get(at), Some(' ') | Some('\t')) {
                at += 1;
            }
            continue;
        }
        if matches!(chars.get(at), Some('-') | Some('+') | Some('*')) {
            let mut next = at + 1;
            while matches!(chars.get(next), Some(' ') | Some('\t')) {
                next += 1;
            }
            if next > at + 1 {
                at = next;
                continue;
            }
        }
        if chars.get(at).is_some_and(|ch| ch.is_ascii_digit()) {
            let mut next = at;
            while chars.get(next).is_some_and(|ch| ch.is_ascii_digit()) {
                next += 1;
            }
            if matches!(chars.get(next), Some('.') | Some(')')) {
                let mut after = next + 1;
                while matches!(chars.get(after), Some(' ') | Some('\t')) {
                    after += 1;
                }
                if after > next + 1 {
                    at = after;
                    continue;
                }
            }
        }
        break;
    }
    let marker = *chars.get(at)?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let mut end = at;
    while chars.get(end) == Some(&marker) {
        end += 1;
    }
    if end - at < 3 || (marker == '`' && chars[end..].contains(&'`')) {
        return None;
    }
    Some(chars[at..end].iter().collect())
}

/// `closes_fence(line, marker)`: same marker character, at least as many
/// characters, then whitespace only.
fn closes_fence(line: &str, marker: &str) -> bool {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let mut expanded = String::with_capacity(trimmed.len());
    let mut column = 0;
    for ch in trimmed.chars() {
        if ch == '\t' {
            let spaces = 4 - column % 4;
            expanded.push_str(&" ".repeat(spaces));
            column += spaces;
        } else {
            expanded.push(ch);
            column += 1;
        }
    }
    let chars: Vec<char> = expanded.chars().collect();
    let mut at = 0;
    while chars.get(at) == Some(&' ') {
        at += 1;
    }
    let marker_chars: Vec<char> = marker.chars().collect();
    let first = marker_chars[0];
    let mut end = at;
    while chars.get(end) == Some(&first) {
        end += 1;
    }
    end - at >= 3
        && end - at >= marker_chars.len()
        && chars[end..].iter().all(|ch| *ch == ' ' || *ch == '\t')
}

fn split_blocks(lines: &[String]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = &lines[index];
        if line.trim().is_empty() {
            index += 1;
            continue;
        }
        if let Some(marker) = fence_opener(line) {
            let mut block = vec![line.clone()];
            index += 1;
            while index < lines.len() {
                block.push(lines[index].clone());
                let closed = closes_fence(&lines[index], &marker);
                index += 1;
                if closed {
                    break;
                }
            }
            blocks.push(Block {
                kind: Kind::Fence,
                lines: block,
            });
            continue;
        }
        if starts_details(line) {
            // Nested <details> stay in one block: depth, not the first close.
            let mut depth: i64 = 0;
            let mut block = Vec::new();
            while index < lines.len() {
                let current = &lines[index];
                block.push(current.clone());
                depth += details_open_count(current) as i64 - details_close_count(current) as i64;
                index += 1;
                if depth <= 0 {
                    break;
                }
            }
            blocks.push(Block {
                kind: Kind::Details,
                lines: block,
            });
            continue;
        }
        if starts_table(lines, index) {
            let piped = is_table_row(line);
            let mut block = Vec::new();
            while index < lines.len()
                && !lines[index].trim().is_empty()
                && (is_table_row(&lines[index]) || (!piped && lines[index].contains('|')))
            {
                block.push(lines[index].clone());
                index += 1;
            }
            blocks.push(Block {
                kind: Kind::Table,
                lines: block,
            });
            continue;
        }
        let mut block = vec![line.clone()];
        index += 1;
        while index < lines.len()
            && !lines[index].trim().is_empty()
            && fence_opener(&lines[index]).is_none()
            && !starts_details(&lines[index])
            && !starts_table(lines, index)
        {
            block.push(lines[index].clone());
            index += 1;
        }
        blocks.push(Block {
            kind: Kind::Paragraph,
            lines: block,
        });
    }
    blocks
}

/// Group lines into runs joined by `\n` of at most `budget` chars. A single
/// over-wide line is cut into `budget`-char groups.
fn greedy_lines(lines: &[String], budget: usize) -> Vec<Vec<String>> {
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut current_len = 0;
    for line in lines {
        let len = char_len(line);
        if len > budget {
            if !current.is_empty() {
                groups.push(std::mem::take(&mut current));
                current_len = 0;
            }
            let step = budget.max(1);
            let chars: Vec<char> = line.chars().collect();
            for start in (0..chars.len()).step_by(step) {
                let end = (start + step).min(chars.len());
                groups.push(vec![chars[start..end].iter().collect()]);
            }
            // Upstream logs a warning with both lengths here; this crate has
            // no logger seam and the part is already cut safely.
            continue;
        }
        if !current.is_empty() && current_len + 1 + len > budget {
            groups.push(std::mem::take(&mut current));
            current_len = 0;
        }
        current_len += len + usize::from(current_len > 0);
        current.push(line.clone());
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

fn fit_fence(block: &[String], limit: usize) -> Vec<String> {
    let marker = fence_opener(&block[0]).unwrap_or_else(|| "```".to_string());
    let opener = block[0].trim_end().to_string();
    let has_closer = block.len() > 1 && closes_fence(&block[block.len() - 1], &marker);
    let body = if has_closer {
        &block[1..block.len() - 1]
    } else {
        &block[1..]
    };
    let budget = limit
        .checked_sub(char_len(&opener))
        .and_then(|left| left.checked_sub(if has_closer { char_len(&marker) + 1 } else { 0 }))
        .and_then(|left| left.checked_sub(2))
        .filter(|budget| *budget >= 1);
    let Some(budget) = budget else {
        return vec![take_chars(&block.join("\n"), limit)];
    };
    greedy_lines(body, budget)
        .into_iter()
        .map(|group| {
            let mut part = opener.clone();
            part.push('\n');
            part.push_str(&group.join("\n"));
            if has_closer {
                part.push('\n');
                part.push_str(&marker);
            }
            part
        })
        .collect()
}

fn fit_table(block: &[String], limit: usize) -> Vec<String> {
    let header_count = if block.len() > 2 { 2 } else { 1 };
    let header = &block[..header_count];
    let rows = &block[header_count..];
    let header_len = char_len(&header.join("\n")) + 1;
    let budget = match limit.checked_sub(header_len) {
        Some(budget) if budget >= 1 && !rows.is_empty() => budget,
        _ => {
            return greedy_lines(block, limit)
                .into_iter()
                .map(|group| group.join("\n"))
                .collect();
        }
    };
    greedy_lines(rows, budget)
        .into_iter()
        .map(|group| {
            let mut part = header.to_vec();
            part.extend(group);
            part.join("\n")
        })
        .collect()
}

/// None when the element has no recognizable `<summary>` head or closing
/// tag, a nested element inside the head, or no room for a body.
fn fit_details(block: &[String], limit: usize) -> Option<Vec<String>> {
    let text = block.join("\n");
    let head_end = summary_end(&text)?;
    let tail = text.trim_end();
    if !tail.to_ascii_lowercase().ends_with(DETAILS_CLOSE_TAG) {
        return None;
    }
    let body_end = tail.len() - DETAILS_CLOSE_TAG.len();
    if body_end < head_end {
        return None;
    }
    let head = &text[..head_end];
    let body = text[head_end..body_end].trim_matches('\n');
    let first_char = head.chars().next().map_or(0, |ch| ch.len_utf8());
    if details_open_count(&head[first_char..]) > 0 {
        return None;
    }
    let budget = limit
        .checked_sub(char_len(head))
        .and_then(|left| left.checked_sub(char_len(DETAILS_REOPEN_SUFFIX)))
        .filter(|budget| *budget >= 64);
    let budget = budget?;
    if body.trim().is_empty() {
        return None;
    }
    Some(
        split_rich_parts(body, budget)
            .into_iter()
            .map(|part| format!("{head}\n\n{part}\n\n</details>"))
            .collect(),
    )
}

fn fit_block(kind: Kind, block: &[String], limit: usize) -> Vec<String> {
    let text = block.join("\n");
    if char_len(&text) <= limit {
        return vec![text];
    }
    match kind {
        Kind::Fence => fit_fence(block, limit),
        Kind::Table => fit_table(block, limit),
        Kind::Details => fit_details(block, limit).unwrap_or_else(|| {
            greedy_lines(block, limit)
                .into_iter()
                .map(|group| group.join("\n"))
                .collect()
        }),
        Kind::Paragraph => greedy_lines(block, limit)
            .into_iter()
            .map(|group| group.join("\n"))
            .collect(),
    }
}

/// Split `content` into consecutive parts of at most `limit` chars on block
/// boundaries. Parts re-join into `content` with a blank line whenever no
/// single block exceeds `limit`; an oversized block is split structurally.
/// Content already within `limit` comes back as the single original string.
pub fn split_rich_parts(content: &str, limit: usize) -> Vec<String> {
    if limit == 0 || char_len(content) <= limit {
        return vec![content.to_string()];
    }
    let lines = split_lines(content);
    let mut pieces = Vec::new();
    for block in split_blocks(&lines) {
        pieces.extend(fit_block(block.kind, &block.lines, limit));
    }
    let mut parts: Vec<String> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut current_len = 0;
    for piece in pieces {
        let piece_len = char_len(&piece);
        let mut added = piece_len + if current.is_empty() { 0 } else { char_len(BLOCK_SEPARATOR) };
        if !current.is_empty() && current_len + added > limit {
            parts.push(current.join(BLOCK_SEPARATOR));
            current.clear();
            current_len = 0;
            added = piece_len;
        }
        current.push(piece);
        current_len += added;
    }
    if !current.is_empty() {
        parts.push(current.join(BLOCK_SEPARATOR));
    }
    parts
}

/// True when every `<details` has a matching `</details>`.
pub fn details_balanced(text: &str) -> bool {
    details_open_count(text) == details_close_count(text)
}

/// `_fitting_parts`: the parts whose SENT markdown fits the caller's real
/// check. Normalization grows a part (hard breaks, escapes), so a split that
/// overflows is retried at 7/8 and 3/4 of `cap`. One part already fitting is
/// not a split. A balanced `<details>` that a part would cut is refused.
pub fn fitting_parts(
    content: &str,
    cap: usize,
    fits: impl Fn(&str) -> bool,
) -> Option<Vec<String>> {
    if cap == 0 {
        return None;
    }
    let mut fitted = None;
    for budget in [cap, cap * 7 / 8, cap * 3 / 4] {
        let parts = split_rich_parts(content, budget);
        if parts.iter().all(|part| fits(part)) {
            fitted = Some(parts);
            break;
        }
    }
    let parts = fitted?;
    if parts.len() <= 1 {
        return None;
    }
    if details_balanced(content) && !parts.iter().all(|part| details_balanced(part)) {
        return None;
    }
    Some(parts)
}
