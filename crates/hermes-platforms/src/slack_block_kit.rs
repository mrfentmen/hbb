//! Port of `plugins/platforms/slack/block_kit.py` (pinned `a6d60ed`).
//!
//! Pure renderer from agent markdown to Slack Block Kit blocks plus the
//! last-resort outbound clamp applied before `chat.postMessage` /
//! `chat.update`. Both functions are total: unexpected shape degrades to
//! `None`, so the caller can always send the plain `text` fallback and never
//! loses a message. Blocks are `serde_json::Value` objects, matching the
//! adapter's JSON wire shape.
//!
//! Divergences: the Python `mrkdwn_fn` seam is an optional `&dyn Fn`; callers
//! that do not convert markdown pass `None` (identity). Whitespace uses Rust's
//! `White_Space` set; Python `\s` also matches the four ASCII separator
//! controls (U+001C–U+001F), which normal agent markdown does not emit.

use serde_json::{json, Value};

/// Slack's hard block limit per message.
pub const MAX_BLOCKS: usize = 50;
/// `section` / `context` text object limit.
pub const MAX_SECTION_TEXT: usize = 3000;
/// `header` plain-text limit.
pub const MAX_HEADER_TEXT: usize = 150;
/// Native table structural limits.
pub const MAX_TABLE_ROWS: usize = 100;
pub const MAX_TABLE_COLS: usize = 20;
pub const MAX_TABLE_CHARS: usize = 10_000;

#[derive(Clone, Default, PartialEq, Eq)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

impl Style {
    fn with(&self, key: &str) -> Self {
        let mut out = self.clone();
        match key {
            "bold" => out.bold = true,
            "italic" => out.italic = true,
            "strike" => out.strike = true,
            "code" => out.code = true,
            _ => {}
        }
        out
    }

    fn to_value(&self) -> Option<Value> {
        let mut style = serde_json::Map::new();
        if self.bold {
            style.insert("bold".into(), json!(true));
        }
        if self.italic {
            style.insert("italic".into(), json!(true));
        }
        if self.strike {
            style.insert("strike".into(), json!(true));
        }
        if self.code {
            style.insert("code".into(), json!(true));
        }
        if style.is_empty() {
            None
        } else {
            Some(Value::Object(style))
        }
    }
}

// ---------------------------------------------------------------------------
// Small string helpers — Python slices/len are codepoint based
// ---------------------------------------------------------------------------

fn char_len(s: &str) -> usize {
    s.chars().count()
}

fn take_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn leading_ws(line: &str) -> (usize, String) {
    let end = line
        .char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map(|(i, _)| i)
        .unwrap_or(line.len());
    (end, line[..end].to_string())
}

fn skip_ws(line: &str, mut i: usize) -> usize {
    while i < line.len() {
        let c = line[i..].chars().next().unwrap();
        if !c.is_whitespace() {
            break;
        }
        i += c.len_utf8();
    }
    i
}

fn skip_digits(line: &str, mut i: usize) -> usize {
    while i < line.len() {
        let c = line[i..].chars().next().unwrap();
        if c.to_digit(10).is_none() {
            break;
        }
        i += c.len_utf8();
    }
    i
}

// ---------------------------------------------------------------------------
// Line classification
// ---------------------------------------------------------------------------

/// `^\s{0,3}([-*_])(?:\s*\1){2,}\s*$`
fn is_hr(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() && i < 3 && chars[i].is_whitespace() {
        i += 1;
    }
    if i >= chars.len() || !matches!(chars[i], '-' | '*' | '_') {
        return false;
    }
    let mark = chars[i];
    i += 1;
    let mut count = 0;
    loop {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i < chars.len() && chars[i] == mark {
            count += 1;
            i += 1;
        } else {
            break;
        }
    }
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    count >= 2 && i == chars.len()
}

/// `^\s{0,3}(#{1,6})\s+(.+?)\s*#*\s*$` — returns the captured heading text.
fn header_match(line: &str) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < 3 && i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    let start = i;
    while i < chars.len() && chars[i] == '#' {
        i += 1;
    }
    if !(1..=6).contains(&(i - start)) || i >= chars.len() || !chars[i].is_whitespace() {
        return None;
    }
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    let text: String = chars[i..]
        .iter()
        .collect::<String>()
        .trim_end()
        .trim_end_matches('#')
        .trim_end()
        .to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// `^\s*(`{3,}|~{3,})(.*)$` — returns the exact fence marker.
fn fence_match(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|c| *c == ch).count();
    if count < 3 {
        return None;
    }
    Some(std::iter::repeat(ch).take(count).collect())
}

/// `^\s{0,3}>\s?(.*)$` — returns the quote content.
fn quote_match(line: &str) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < 3 && i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    if i >= chars.len() || chars[i] != '>' {
        return None;
    }
    i += 1;
    if i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    Some(chars[i..].iter().collect())
}

/// `^(\s*)[-*+]\s+(.*)$` — `(indent, text)`.
fn bullet_match(line: &str) -> Option<(String, String)> {
    let (idx, ws) = leading_ws(line);
    let bytes = line.as_bytes();
    if idx >= bytes.len() || !matches!(bytes[idx], b'-' | b'*' | b'+') {
        return None;
    }
    let after = skip_ws(line, idx + 1);
    if after == idx + 1 {
        return None;
    }
    Some((ws, line[after..].to_string()))
}

/// `^(\s*)(\d+)[.)]\s+(.*)$` — `(indent, text)`.
fn ordered_match(line: &str) -> Option<(String, String)> {
    let (idx, ws) = leading_ws(line);
    let after_digits = skip_digits(line, idx);
    if after_digits == idx || after_digits >= line.len() {
        return None;
    }
    let bytes = line.as_bytes();
    if !matches!(bytes[after_digits], b'.' | b')') {
        return None;
    }
    let after = skip_ws(line, after_digits + 1);
    if after == after_digits + 1 {
        return None;
    }
    Some((ws, line[after..].to_string()))
}

/// `(indent, ordered, text)` for a markdown list item.
fn list_match(line: &str) -> Option<(String, bool, String)> {
    if let Some((ws, text)) = bullet_match(line) {
        Some((ws, false, text))
    } else {
        ordered_match(line).map(|(ws, text)| (ws, true, text))
    }
}

fn indent_level(spaces: &str) -> usize {
    let width: usize = spaces.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum();
    (width / 2).min(5)
}

/// `^\s*\|?\s*:?-{1,}:?\s*(\|\s*:?-{1,}:?\s*)+\|?\s*$`
fn is_table_sep(line: &str) -> bool {
    let s = line.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = s.strip_suffix('|').unwrap_or(s);
    let cells: Vec<&str> = s.split('|').collect();
    cells.len() >= 2
        && cells.iter().all(|cell| {
            let mut c = cell.trim();
            if let Some(rest) = c.strip_prefix(':') {
                c = rest;
            }
            if let Some(rest) = c.strip_suffix(':') {
                c = rest;
            }
            !c.is_empty() && c.chars().all(|ch| ch == '-')
        })
}

// ---------------------------------------------------------------------------
// Inline markdown -> rich_text elements
// ---------------------------------------------------------------------------

/// Find `` `code` `` (opaque, no nested styling).
fn find_code(s: &str, from: usize) -> Option<(usize, usize, String)> {
    let bytes = s.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let mut j = i + 1;
            if j >= bytes.len() || bytes[j] == b'`' {
                i += 1;
                continue;
            }
            while j < bytes.len() && bytes[j] != b'`' {
                j += 1;
            }
            if j < bytes.len() {
                return Some((i, j + 1, s[i + 1..j].to_string()));
            }
            return None;
        }
        i += 1;
    }
    None
}

/// Match the `[^()\s]+(?:\([^()]*\)[^()\s]*)*` URL body starting at `start`;
/// returns the byte just past its closing `)` and the URL text.
fn match_url(s: &str, start: usize) -> Option<(usize, String)> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut idx = 0;
    while idx < chars.len() && chars[idx].0 < start {
        idx += 1;
    }
    if idx >= chars.len() || chars[idx].0 != start {
        return None;
    }
    fn base(c: char) -> bool {
        c != '(' && c != ')' && !c.is_whitespace()
    }
    let mut j = idx;
    while j < chars.len() && base(chars[j].1) {
        j += 1;
    }
    if j == idx {
        return None;
    }
    loop {
        if j >= chars.len() || chars[j].1 != '(' {
            break;
        }
        j += 1;
        while j < chars.len() && chars[j].1 != '(' && chars[j].1 != ')' {
            j += 1;
        }
        if j >= chars.len() || chars[j].1 != ')' {
            return None;
        }
        j += 1;
        while j < chars.len() && base(chars[j].1) {
            j += 1;
        }
    }
    if j >= chars.len() || chars[j].1 != ')' {
        return None;
    }
    let close = chars[j].0;
    Some((close + 1, s[start..close].to_string()))
}

/// `(?<!!)\[([^\]]+)\]\(...\)` — `(start, end, label, url)`.
fn find_markdown_link(s: &str, from: usize) -> Option<(usize, usize, String, String)> {
    let bytes = s.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'[' && (i == 0 || bytes[i - 1] != b'!') {
            if let Some(rel) = s[i + 1..].find(']') {
                let close = i + 1 + rel;
                if close > i + 1 && close + 1 < bytes.len() && bytes[close + 1] == b'(' {
                    if let Some((end, url)) = match_url(s, close + 2) {
                        return Some((i, end, s[i + 1..close].to_string(), url));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// `<scheme:target>` or `<scheme:target|label>` — `(start, end, url, label)`.
fn find_slack_link(s: &str, from: usize) -> Option<(usize, usize, String, Option<String>)> {
    let bytes = s.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let mut j = i + 1;
            if j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                j += 1;
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'+' | b'.' | b'-'))
                {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b':' {
                    j += 1;
                    let target_start = j;
                    while j < bytes.len() && bytes[j] != b'>' && bytes[j] != b'|' {
                        j += 1;
                    }
                    if j > target_start && j < bytes.len() {
                        let url = s[target_start..j].to_string();
                        let label = if bytes[j] == b'|' {
                            j += 1;
                            let label_start = j;
                            while j < bytes.len() && bytes[j] != b'>' {
                                j += 1;
                            }
                            if j == label_start || j >= bytes.len() {
                                i += 1;
                                continue;
                            }
                            Some(s[label_start..j].to_string())
                        } else {
                            None
                        };
                        if j < bytes.len() && bytes[j] == b'>' {
                            return Some((i, j + 1, url, label));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Mention token bodies without angle brackets.
fn find_mention(s: &str, from: usize) -> Option<(usize, usize, String)> {
    let bytes = s.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let mut j = i + 1;
            let body_end = if j < bytes.len() && matches!(bytes[j], b'@' | b'#') {
                j += 1;
                let start = j;
                while j < bytes.len()
                    && (bytes[j].is_ascii_uppercase() || bytes[j].is_ascii_digit())
                {
                    j += 1;
                }
                if j > start {
                    Some(j)
                } else {
                    None
                }
            } else if s[j..].starts_with("!subteam^") {
                j += "!subteam^".len();
                let start = j;
                while j < bytes.len()
                    && (bytes[j].is_ascii_uppercase() || bytes[j].is_ascii_digit())
                {
                    j += 1;
                }
                if j > start {
                    Some(j)
                } else {
                    None
                }
            } else {
                ["!here", "!channel", "!everyone"]
                    .iter()
                    .find(|token| s[j..].starts_with(*token))
                    .map(|token| {
                        j += token.len();
                        j
                    })
            };
            if let Some(end_body) = body_end {
                let body = s[i + 1..end_body].to_string();
                let mut k = end_body;
                if k < bytes.len() && bytes[k] == b'|' {
                    k += 1;
                    while k < bytes.len() && bytes[k] != b'>' {
                        k += 1;
                    }
                }
                if k < bytes.len() && bytes[k] == b'>' {
                    return Some((i, k + 1, body));
                }
            }
        }
        i += 1;
    }
    None
}

/// Drop mention labels so italic parsing cannot split `|dev_ops_alerts`.
fn strip_mention_labels(s: &str) -> String {
    let mut out = String::new();
    let mut pos = 0;
    while let Some((start, end, body)) = find_mention(s, pos) {
        out.push_str(&s[pos..start]);
        out.push('<');
        out.push_str(&body);
        out.push('>');
        pos = end;
    }
    out.push_str(&s[pos..]);
    out
}

fn mention_element(body: &str) -> Option<Value> {
    if let Some(id) = body.strip_prefix('@') {
        Some(json!({"type": "user", "user_id": id}))
    } else if let Some(id) = body.strip_prefix('#') {
        Some(json!({"type": "channel", "channel_id": id}))
    } else if let Some(id) = body.strip_prefix("!subteam^") {
        Some(json!({"type": "usergroup", "usergroup_id": id}))
    } else if let Some(range) = body.strip_prefix('!') {
        Some(json!({"type": "broadcast", "range": range}))
    } else {
        None
    }
}

fn delim2(bytes: &[u8], i: usize) -> bool {
    i + 1 < bytes.len()
        && (bytes[i] == b'*' || bytes[i] == b'_')
        && (bytes[i + 1] == b'*' || bytes[i + 1] == b'_')
}

/// `(?:\*\*|__)(.+?)(?:\*\*|__)`
fn find_bold(s: &str, from: usize) -> Option<(usize, usize, String)> {
    let bytes = s.as_bytes();
    let mut i = from;
    while i + 1 < bytes.len() {
        if delim2(bytes, i) {
            let mut j = i + 2;
            while j + 1 < bytes.len() {
                if delim2(bytes, j) && j > i + 2 {
                    return Some((i, j + 2, s[i + 2..j].to_string()));
                }
                j += 1;
            }
        }
        i += 1;
    }
    None
}

/// `~~(.+?)~~`
fn find_strike(s: &str, from: usize) -> Option<(usize, usize, String)> {
    let bytes = s.as_bytes();
    let mut i = from;
    while i + 1 < bytes.len() {
        if bytes[i] == b'~' && bytes[i + 1] == b'~' {
            let mut j = i + 2;
            while j + 1 < bytes.len() {
                if bytes[j] == b'~' && bytes[j + 1] == b'~' && j > i + 2 {
                    return Some((i, j + 2, s[i + 2..j].to_string()));
                }
                j += 1;
            }
        }
        i += 1;
    }
    None
}

/// `(?<![\*_])(?:\*|_)(?![\*_\s])(.+?)(?<![\*_\s])(?:\*|_)(?![\*_])`
fn find_italic(s: &str, from: usize) -> Option<(usize, usize, String)> {
    let bytes = s.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'*' || bytes[i] == b'_' {
            let prev_ok = s[..i]
                .chars()
                .next_back()
                .is_none_or(|c| c != '*' && c != '_');
            let next_ok = s[i + 1..]
                .chars()
                .next()
                .is_some_and(|c| c != '*' && c != '_' && !c.is_whitespace());
            if prev_ok && next_ok {
                let mut j = i + 1;
                while j < bytes.len() {
                    if bytes[j] == b'*' || bytes[j] == b'_' {
                        let before_ok = s[..j]
                            .chars()
                            .next_back()
                            .is_some_and(|c| c != '*' && c != '_' && !c.is_whitespace());
                        let after_ok = s[j + 1..]
                            .chars()
                            .next()
                            .is_none_or(|c| c != '*' && c != '_');
                        if j > i + 1 && before_ok && after_ok {
                            return Some((i, j + 1, s[i + 1..j].to_string()));
                        }
                    }
                    j += 1;
                }
            }
        }
        i += 1;
    }
    None
}

fn emit_text(elements: &mut Vec<Value>, s: &str, style: &Style) {
    if s.is_empty() {
        return;
    }
    let mut el = serde_json::Map::new();
    el.insert("type".into(), json!("text"));
    el.insert("text".into(), json!(s));
    if let Some(st) = style.to_value() {
        el.insert("style".into(), st);
    }
    elements.push(Value::Object(el));
}

fn emit_link(elements: &mut Vec<Value>, url: &str, text: &str, style: &Style) {
    let mut el = serde_json::Map::new();
    el.insert("type".into(), json!("link"));
    el.insert("url".into(), json!(url));
    el.insert("text".into(), json!(text));
    if let Some(st) = style.to_value() {
        el.insert("style".into(), st);
    }
    elements.push(Value::Object(el));
}

fn walk_code(s: &str, style: &Style, elements: &mut Vec<Value>) {
    let mut pos = 0;
    while let Some((start, end, inner)) = find_code(s, pos) {
        walk_links(&s[pos..start], style, elements);
        emit_text(elements, &inner, &style.with("code"));
        pos = end;
    }
    walk_links(&s[pos..], style, elements);
}

fn walk_links(s: &str, style: &Style, elements: &mut Vec<Value>) {
    let mut pos = 0;
    while let Some((start, end, label, url)) = find_markdown_link(s, pos) {
        walk_slack_links(&s[pos..start], style, elements);
        emit_link(elements, &url, &label, style);
        pos = end;
    }
    walk_slack_links(&s[pos..], style, elements);
}

fn walk_slack_links(s: &str, style: &Style, elements: &mut Vec<Value>) {
    let stripped = strip_mention_labels(s);
    let mut pos = 0;
    while let Some((start, end, url, label)) = find_slack_link(&stripped, pos) {
        walk_emphasis(&stripped[pos..start], style, elements);
        emit_link(elements, &url, label.as_deref().unwrap_or(&url), style);
        pos = end;
    }
    walk_emphasis(&stripped[pos..], style, elements);
}

fn walk_emphasis(s: &str, style: &Style, elements: &mut Vec<Value>) {
    if s.is_empty() {
        return;
    }
    // Priority is by marker kind, not by position, as in the upstream regexes.
    let found = find_bold(s, 0)
        .map(|(a, b, inner)| (a, b, inner, "bold"))
        .or_else(|| find_strike(s, 0).map(|(a, b, inner)| (a, b, inner, "strike")))
        .or_else(|| find_italic(s, 0).map(|(a, b, inner)| (a, b, inner, "italic")));
    if let Some((start, end, inner, key)) = found {
        walk_emphasis(&s[..start], style, elements);
        walk_emphasis(&inner, &style.with(key), elements);
        walk_emphasis(&s[end..], style, elements);
        return;
    }
    let mut pos = 0;
    while let Some((start, end, body)) = find_mention(s, pos) {
        emit_text(elements, &s[pos..start], style);
        if let Some(element) = mention_element(&body) {
            elements.push(element);
        } else {
            emit_text(elements, &s[start..end], style);
        }
        pos = end;
    }
    emit_text(elements, &s[pos..], style);
}

fn inline_elements(text: &str) -> Vec<Value> {
    let mut elements = Vec::new();
    walk_code(text, &Style::default(), &mut elements);
    if elements.is_empty() {
        vec![json!({"type": "text", "text": text})]
    } else {
        elements
    }
}

// ---------------------------------------------------------------------------
// Structural block builders
// ---------------------------------------------------------------------------

/// Slack rejects zero-length text elements; substitute one space instead.
fn nonempty_elements(elements: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = elements
        .into_iter()
        .filter(|e| {
            !((e.get("type").and_then(Value::as_str) == Some("text"))
                && e.get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .is_empty())
        })
        .collect();
    if out.is_empty() {
        out.push(json!({"type": "text", "text": " "}));
    }
    out
}

fn header_block(text: &str) -> Option<Value> {
    let clean: String = text
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '~' | '`'))
        .collect::<String>()
        .trim()
        .to_string();
    if clean.is_empty() {
        return None;
    }
    let clean = if char_len(&clean) > MAX_HEADER_TEXT {
        format!("{}…", take_chars(&clean, MAX_HEADER_TEXT - 1))
    } else {
        clean
    };
    Some(json!({
        "type": "header",
        "text": {"type": "plain_text", "text": clean, "emoji": true},
    }))
}

fn divider_block() -> Value {
    json!({"type": "divider"})
}

fn rich_text_block(kind: &str, children: Vec<Value>) -> Value {
    json!({
        "type": "rich_text",
        "elements": [{"type": kind, "elements": nonempty_elements(children)}],
    })
}

fn preformatted_block(text: &str) -> Value {
    rich_text_block(
        "rich_text_preformatted",
        vec![json!({"type": "text", "text": text.trim_end_matches('\n')})],
    )
}

fn quote_block(lines: &[String]) -> Value {
    let mut children = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            children.push(json!({"type": "text", "text": "\n"}));
        }
        children.extend(inline_elements(line));
    }
    rich_text_block("rich_text_quote", children)
}

fn list_block(items: &[(usize, bool, String)]) -> Value {
    let mut elements: Vec<Value> = Vec::new();
    let mut cur_key: Option<(usize, bool)> = None;
    for (indent, ordered, text) in items {
        let key = (*indent, *ordered);
        if cur_key != Some(key) {
            elements.push(json!({
                "type": "rich_text_list",
                "style": if *ordered { "ordered" } else { "bullet" },
                "indent": *indent,
                "elements": [],
            }));
            cur_key = Some(key);
        }
        let section = json!({
            "type": "rich_text_section",
            "elements": nonempty_elements(inline_elements(text)),
        });
        elements
            .last_mut()
            .unwrap()
            .as_object_mut()
            .unwrap()
            .get_mut("elements")
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(section);
    }
    json!({"type": "rich_text", "elements": elements})
}

fn section_block(text: &str) -> Value {
    json!({"type": "section", "text": {"type": "mrkdwn", "text": text}})
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

fn parse_alignment(sep_line: &str) -> Vec<&'static str> {
    let stripped = sep_line.trim().trim_matches('|');
    stripped
        .split('|')
        .map(|cell| {
            let c = cell.trim();
            match (c.starts_with(':'), c.ends_with(':')) {
                (true, true) => "center",
                (false, true) => "right",
                _ => "left",
            }
        })
        .collect()
}

fn split_row(row: &str) -> Vec<String> {
    let stripped = row.trim().trim_matches('|');
    let protected = stripped.replace("\\|", "\u{0}PIPE\u{0}");
    protected
        .split('|')
        .map(|cell| cell.trim().replace("\u{0}PIPE\u{0}", "|"))
        .collect()
}

fn rich_text_cell(text: &str) -> Value {
    rich_text_block("rich_text_section", inline_elements(text))
}

fn table_block(rows: &[String], sep_line: &str) -> Option<Value> {
    let mut parsed: Vec<Vec<String>> = rows
        .iter()
        .filter(|r| !r.trim().is_empty())
        .map(|r| split_row(r))
        .collect();
    if parsed.is_empty() {
        return None;
    }
    let ncols = parsed.iter().map(Vec::len).max().unwrap_or(0);
    if parsed.len() > MAX_TABLE_ROWS || ncols > MAX_TABLE_COLS {
        return None;
    }
    for row in &mut parsed {
        row.resize(ncols, String::new());
    }
    let total: usize = parsed
        .iter()
        .flat_map(|row| row.iter())
        .map(|cell| char_len(cell))
        .sum();
    if total > MAX_TABLE_CHARS {
        return None;
    }
    let aligns = parse_alignment(sep_line);
    let padded: Vec<&str> = (0..ncols)
        .map(|c| aligns.get(c).copied().unwrap_or("left"))
        .collect();
    let last_non_default = padded.iter().rposition(|a| *a != "left").map(|i| i + 1);
    let column_settings: Vec<Value> = padded[..last_non_default.unwrap_or(0)]
        .iter()
        .map(|a| json!({"align": a}))
        .collect();
    let cells: Vec<Value> = parsed
        .iter()
        .map(|row| Value::Array(row.iter().map(|cell| rich_text_cell(cell)).collect()))
        .collect();
    let mut block = json!({"type": "table", "rows": cells});
    if !column_settings.is_empty() {
        block
            .as_object_mut()
            .unwrap()
            .insert("column_settings".into(), json!(column_settings));
    }
    Some(block)
}

fn ljust(s: &str, width: usize) -> String {
    let len = char_len(s);
    if len >= width {
        s.to_string()
    } else {
        format!("{}{}", s, " ".repeat(width - len))
    }
}

fn render_table(rows: &[String]) -> String {
    let mut parsed: Vec<Vec<String>> = rows.iter().map(|r| split_row(r)).collect();
    if parsed.is_empty() {
        return rows.join("\n");
    }
    let ncols = parsed.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut parsed {
        row.resize(ncols, String::new());
    }
    let widths: Vec<usize> = (0..ncols)
        .map(|c| parsed.iter().map(|r| char_len(&r[c])).max().unwrap_or(0))
        .collect();
    let mut out = Vec::new();
    for (ri, row) in parsed.iter().enumerate() {
        let line: Vec<String> = (0..ncols).map(|c| ljust(&row[c], widths[c])).collect();
        out.push(line.join(" | ").trim_end().to_string());
        if ri == 0 {
            out.push(
                widths
                    .iter()
                    .map(|w| "-".repeat(*w))
                    .collect::<Vec<_>>()
                    .join("-+-"),
            );
        }
    }
    out.join("\n")
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

/// Split text into at most `limit`-char chunks on line, then hard, boundaries.
/// Fence markers are closed/reopened so each chunk stands alone.
pub fn split_text(text: &str, limit: usize) -> Vec<String> {
    if char_len(text) <= limit {
        return vec![text.to_string()];
    }
    let has_fence = text.contains("```");
    let split_limit = if has_fence {
        limit.saturating_sub(8).max(limit / 2).max(1)
    } else {
        limit
    };
    let mut out = Vec::new();
    let mut remaining = text.to_string();
    while char_len(&remaining) > split_limit {
        let prefix_end = remaining
            .char_indices()
            .nth(split_limit)
            .map(|(i, _)| i)
            .unwrap_or(remaining.len());
        let cut = remaining[..prefix_end]
            .rfind('\n')
            .filter(|i| *i > 0)
            .unwrap_or(prefix_end);
        out.push(remaining[..cut].to_string());
        remaining = remaining[cut..].trim_start_matches('\n').to_string();
    }
    if !remaining.is_empty() {
        out.push(remaining);
    }
    if out.len() > 1 && has_fence {
        let mut balanced = Vec::new();
        let mut reopen = false;
        for chunk in out {
            let mut chunk = if reopen {
                format!("```\n{chunk}")
            } else {
                chunk
            };
            let odd = chunk.matches("```").count() % 2 == 1;
            if odd {
                chunk.push_str("\n```");
            }
            reopen = odd;
            balanced.push(chunk);
        }
        out = balanced;
    }
    out
}

fn flush_para(para: &mut Vec<String>, blocks: &mut Vec<Value>, fmt: &dyn Fn(&str) -> String) {
    let joined = para.join("\n");
    para.clear();
    let text = joined.trim();
    if text.is_empty() {
        return;
    }
    let rendered = fmt(text);
    for chunk in split_text(&rendered, MAX_SECTION_TEXT) {
        blocks.push(section_block(&chunk));
    }
}

/// Convert agent markdown to a Slack Block Kit `blocks` list.
///
/// `mrkdwn_fn` converts a paragraph to Slack mrkdwn for `section` blocks; the
/// adapter passes its existing `format_message`. `None` uses the raw text.
/// Returns `None` for empty, oversized (>= 51 blocks) or unparseable content.
pub fn render_blocks(
    markdown: &str,
    mrkdwn_fn: Option<&dyn Fn(&str) -> String>,
) -> Option<Vec<Value>> {
    if markdown.trim().is_empty() {
        return None;
    }
    let identity = |s: &str| s.to_string();
    let identity_ref: &dyn Fn(&str) -> String = &identity;
    let fmt: &dyn Fn(&str) -> String = mrkdwn_fn.unwrap_or(identity_ref);
    let normalized = markdown.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let n = lines.len();
    let mut blocks: Vec<Value> = Vec::new();
    let mut para: Vec<String> = Vec::new();
    let mut i = 0;

    while i < n {
        let line = lines[i];
        if line.trim().is_empty() {
            flush_para(&mut para, &mut blocks, fmt);
            i += 1;
            continue;
        }
        if let Some(marker) = fence_match(line) {
            flush_para(&mut para, &mut blocks, fmt);
            let mut body = Vec::new();
            i += 1;
            while i < n && !lines[i].trim_start().starts_with(&marker) {
                body.push(lines[i].to_string());
                i += 1;
            }
            i += 1;
            blocks.push(preformatted_block(&body.join("\n")));
            continue;
        }
        if is_hr(line) {
            flush_para(&mut para, &mut blocks, fmt);
            blocks.push(divider_block());
            i += 1;
            continue;
        }
        if let Some(text) = header_match(line) {
            flush_para(&mut para, &mut blocks, fmt);
            if let Some(block) = header_block(&text) {
                blocks.push(block);
            }
            i += 1;
            continue;
        }
        if line.contains('|') && i + 1 < n && is_table_sep(lines[i + 1]) {
            flush_para(&mut para, &mut blocks, fmt);
            let sep_line = lines[i + 1].to_string();
            let mut trows = vec![line.to_string()];
            i += 2;
            while i < n && lines[i].contains('|') && !lines[i].trim().is_empty() {
                trows.push(lines[i].to_string());
                i += 1;
            }
            match table_block(&trows, &sep_line) {
                Some(block) => blocks.push(block),
                None => blocks.push(preformatted_block(&render_table(&trows))),
            }
            continue;
        }
        if let Some(content) = quote_match(line) {
            flush_para(&mut para, &mut blocks, fmt);
            let mut qlines = vec![content];
            i += 1;
            while i < n {
                match quote_match(lines[i]) {
                    Some(content) => {
                        qlines.push(content);
                        i += 1;
                    }
                    None => break,
                }
            }
            blocks.push(quote_block(&qlines));
            continue;
        }
        if list_match(line).is_some() {
            flush_para(&mut para, &mut blocks, fmt);
            let mut items: Vec<(usize, bool, String)> = Vec::new();
            while i < n {
                if let Some((ws, ordered, text)) = list_match(lines[i]) {
                    items.push((indent_level(&ws), ordered, text));
                    i += 1;
                } else if !lines[i].trim().is_empty()
                    && (lines[i].starts_with(' ') || lines[i].starts_with('\t'))
                    && !items.is_empty()
                {
                    let last = items.last_mut().unwrap();
                    last.2.push(' ');
                    last.2.push_str(lines[i].trim());
                    i += 1;
                } else if lines[i].trim().is_empty() && !items.is_empty() {
                    let mut j = i + 1;
                    while j < n && lines[j].trim().is_empty() {
                        j += 1;
                    }
                    if j < n && list_match(lines[j]).is_some() {
                        i = j;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            blocks.push(list_block(&items));
            continue;
        }
        para.push(line.to_string());
        i += 1;
    }
    flush_para(&mut para, &mut blocks, fmt);

    if blocks.is_empty() || blocks.len() > MAX_BLOCKS {
        None
    } else {
        Some(blocks)
    }
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

fn clamp_text_obj(obj: &Value, limit: usize) -> Value {
    let Some(text) = obj.get("text").and_then(Value::as_str) else {
        return obj.clone();
    };
    if char_len(text) <= limit {
        return obj.clone();
    }
    let mut clamped = obj.clone();
    let truncated = take_chars(text, limit - 1);
    clamped["text"] = json!(format!("{}…", truncated.trim_end()));
    clamped
}

/// Clamp an outbound `blocks` payload to Slack's hard limits.
///
/// Section/context text is truncated to 3000 chars, header text to 150; empty
/// blocks are dropped, `null` table `column_settings` entries fixed, and the
/// list capped at 50. Returns `None` when nothing valid remains.
pub fn sanitize_blocks(blocks: &[Value]) -> Option<Vec<Value>> {
    if blocks.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for block in blocks {
        let Some(obj) = block.as_object() else {
            continue;
        };
        let Some(btype) = obj.get("type").and_then(Value::as_str) else {
            continue;
        };
        let mut out_block = block.clone();
        let map = out_block.as_object_mut().unwrap();
        match btype {
            "section" => {
                let has_body = truthy(obj.get("fields")) || truthy(obj.get("accessory"));
                if let Some(text_obj) = obj.get("text").and_then(Value::as_object) {
                    let text = text_obj.get("text").and_then(Value::as_str).unwrap_or("");
                    if text.trim().is_empty() && !has_body {
                        continue;
                    }
                    let clamped =
                        clamp_text_obj(&Value::Object(text_obj.clone()), MAX_SECTION_TEXT);
                    if clamped.get("text").and_then(Value::as_str) != Some(text) {
                        map.insert("text".into(), clamped);
                    }
                } else if !has_body {
                    continue;
                }
            }
            "header" => {
                let Some(text_obj) = obj.get("text").and_then(Value::as_object) else {
                    continue;
                };
                let text = text_obj.get("text").and_then(Value::as_str).unwrap_or("");
                if text.trim().is_empty() {
                    continue;
                }
                let clamped = clamp_text_obj(&Value::Object(text_obj.clone()), MAX_HEADER_TEXT);
                if clamped.get("text").and_then(Value::as_str) != Some(text) {
                    map.insert("text".into(), clamped);
                }
            }
            "context" => {
                let elements: Vec<Value> = obj
                    .get("elements")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if elements.is_empty() {
                    continue;
                }
                let mut changed = false;
                let clamped: Vec<Value> = elements
                    .iter()
                    .map(|el| {
                        let is_text = el
                            .as_object()
                            .and_then(|o| o.get("type"))
                            .and_then(Value::as_str)
                            .is_some_and(|t| matches!(t, "mrkdwn" | "plain_text"));
                        if is_text {
                            let c = clamp_text_obj(el, MAX_SECTION_TEXT);
                            if c != *el {
                                changed = true;
                            }
                            c
                        } else {
                            el.clone()
                        }
                    })
                    .collect();
                if changed {
                    map.insert("elements".into(), json!(clamped));
                }
            }
            "rich_text" | "actions" | "context_actions" => {
                if !truthy(obj.get("elements")) {
                    continue;
                }
            }
            "table" => {
                if !truthy(obj.get("rows")) {
                    continue;
                }
                if let Some(settings) = obj.get("column_settings").and_then(Value::as_array) {
                    if settings.iter().any(|cs| !cs.is_object()) {
                        let mut fixed: Vec<Value> = settings
                            .iter()
                            .map(|cs| {
                                if cs.is_object() {
                                    cs.clone()
                                } else {
                                    json!({})
                                }
                            })
                            .collect();
                        while fixed.last().is_some_and(|cs| !truthy(Some(cs))) {
                            fixed.pop();
                        }
                        if fixed.is_empty() {
                            map.remove("column_settings");
                        } else {
                            map.insert("column_settings".into(), json!(fixed));
                        }
                    }
                }
            }
            _ => {}
        }
        out.push(out_block);
    }
    if out.is_empty() {
        None
    } else {
        out.truncate(MAX_BLOCKS);
        Some(out)
    }
}
