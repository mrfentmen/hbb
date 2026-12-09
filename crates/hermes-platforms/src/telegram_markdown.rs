//! PARITY: `plugins/platforms/telegram/telegram_markdown.py` @ `a6d60ed` (792 LOC).
//!
//! Markdown -> Telegram MarkdownV2 conversion (the legacy, non-rich send path),
//! plus the rich-message helpers (`degrade_unrenderable_links`,
//! `normalize_rich_latex`, `escape_rich_currency_dollars`). Behaviour, offsets
//! and output strings follow the upstream module; there is no regex crate in
//! this crate, so the patterns are scanned directly over `char` slices (the
//! Python offsets are code-point offsets, so byte slicing would diverge on
//! non-ASCII text).
//!
//! Checks deferred — agent execution disabled (RULES §0.1).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

type T = Vec<char>;

fn t(s: &str) -> T {
    s.chars().collect()
}
fn s(c: &[char]) -> String {
    c.iter().collect()
}
fn eq_at(x: &[char], i: usize, pat: &str) -> bool {
    let p = t(pat);
    i + p.len() <= x.len() && x[i..i + p.len()] == p[..]
}
fn eq_ci_at(x: &[char], i: usize, pat: &str) -> bool {
    let p = t(pat);
    if i + p.len() > x.len() {
        return false;
    }
    x[i..i + p.len()]
        .iter()
        .zip(p.iter())
        .all(|(a, b)| a.eq_ignore_ascii_case(b))
}
fn find_pat(x: &[char], pat: &str, from: usize, to: usize) -> Option<usize> {
    let p = t(pat);
    if p.is_empty() || from > to || to > x.len() || p.len() > to {
        return None;
    }
    (from..=to.saturating_sub(p.len())).find(|&i| x[i..i + p.len()] == p[..])
}
fn find_char(x: &[char], ch: char, from: usize, to: usize) -> Option<usize> {
    (from.min(x.len())..to.min(x.len())).find(|&i| x[i] == ch)
}
fn rfind_char(x: &[char], ch: char, from: usize, to: usize) -> Option<usize> {
    let end = to.min(x.len());
    (from.min(end)..end).rev().find(|&i| x[i] == ch)
}
fn bisect_left(v: &[usize], val: usize) -> usize {
    let (mut lo, mut hi) = (0, v.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if v[mid] < val {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}
fn is_ws(c: char) -> bool {
    c.is_whitespace()
}
fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}
fn trim(x: &[char]) -> &[char] {
    let mut a = 0;
    let mut b = x.len();
    while a < b && is_ws(x[a]) {
        a += 1;
    }
    while b > a && is_ws(x[b - 1]) {
        b -= 1;
    }
    &x[a..b]
}
fn escaped_at(x: &[char], pos: usize) -> bool {
    let mut slash = pos;
    while slash > 0 && x[slash - 1] == '\\' {
        slash -= 1;
    }
    (pos - slash) % 2 == 1
}

fn needs_escape(c: char) -> bool {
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
}
fn escape_md(x: &[char]) -> T {
    let mut out = T::with_capacity(x.len());
    for &c in x {
        if needs_escape(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Escapes every MarkdownV2 special character with a preceding backslash.
pub fn escape_mdv2(text: &str) -> String {
    s(&escape_md(&t(text)))
}

/// Stash behind placeholders that survive the escaping passes. Values only
/// nest keys stashed before them, so expansion in insertion order resolves
/// every nesting in one pass.
#[derive(Default)]
struct Stash {
    values: Vec<T>,
    next: usize,
}

impl Stash {
    fn put(&mut self, value: T) -> T {
        let key = t(&format!("\u{0}PH{}\u{0}", self.next));
        self.next += 1;
        self.values.push(value);
        key
    }
    fn expand(&self, text: &[char]) -> T {
        let mut expanded: Vec<T> = Vec::with_capacity(self.values.len());
        for value in &self.values {
            expanded.push(expand_once(value, &expanded));
        }
        expand_once(text, &expanded)
    }
}

fn expand_once(text: &[char], expanded: &[T]) -> T {
    let mut out = T::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == '\u{0}' && eq_at(text, i + 1, "PH") {
            let mut j = i + 3;
            let mut any = false;
            let mut n = 0usize;
            while j < text.len() && text[j].is_ascii_digit() {
                n = n
                    .saturating_mul(10)
                    .saturating_add((text[j] as u8 - b'0') as usize);
                any = true;
                j += 1;
            }
            if any && j < text.len() && text[j] == '\u{0}' {
                if let Some(value) = expanded.get(n) {
                    out.extend_from_slice(value);
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(text[i]);
        i += 1;
    }
    out
}

// ── GFM table -> bold heading + bullet groups (gateway/platforms/helpers.py) ──

fn is_table_separator(line: &[char]) -> bool {
    let line = trim(line);
    if line.is_empty() {
        return false;
    }
    let mut cells: Vec<T> = vec![T::new()];
    for &c in line {
        if c == '|' {
            cells.push(T::new());
        } else {
            cells.last_mut().unwrap().push(c);
        }
    }
    if cells.first().is_some_and(|c| trim(c).is_empty()) {
        cells.remove(0);
    }
    if cells.last().is_some_and(|c| trim(c).is_empty()) {
        cells.pop();
    }
    cells.len() >= 2
        && cells.iter().all(|cell| {
            let cell = trim(cell);
            let cell = if cell.first() == Some(&':') {
                &cell[1..]
            } else {
                cell
            };
            let cell = if cell.last() == Some(&':') {
                &cell[..cell.len() - 1]
            } else {
                cell
            };
            !cell.is_empty() && cell.iter().all(|c| *c == '-')
        })
}

/// `split_table_row`: split on unescaped pipes outside paired backtick spans.
fn split_table_row(row: &[char]) -> Vec<String> {
    let mut segments: Vec<T> = vec![T::new()];
    let mut i = 0;
    while i < row.len() {
        if row[i] == '\\' && i + 1 < row.len() {
            segments.last_mut().unwrap().push(row[i]);
            segments.last_mut().unwrap().push(row[i + 1]);
            i += 2;
            continue;
        }
        if row[i] == '`' {
            let start = i;
            while i < row.len() && row[i] == '`' {
                i += 1;
            }
            let width = i - start;
            let mut j = i;
            let mut close = None;
            while j < row.len() {
                if row[j] == '`' {
                    let a = j;
                    while j < row.len() && row[j] == '`' {
                        j += 1;
                    }
                    if j - a == width {
                        close = Some(j);
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            let end = close.unwrap_or(i);
            segments
                .last_mut()
                .unwrap()
                .extend_from_slice(&row[start..end]);
            i = end;
            continue;
        }
        if row[i] == '|' {
            segments.push(T::new());
            i += 1;
            continue;
        }
        segments.last_mut().unwrap().push(row[i]);
        i += 1;
    }
    let mut cells: Vec<String> = segments.iter().map(|c| s(trim(c))).collect();
    if cells.first().is_some_and(String::is_empty) {
        cells.remove(0);
    }
    if cells.last().is_some_and(String::is_empty) {
        cells.pop();
    }
    cells
}

fn render_table_block(block: &[T]) -> String {
    let headers = if block.len() >= 3 {
        split_table_row(&block[0])
    } else {
        Vec::new()
    };
    if headers.len() < 2 {
        return block.iter().map(|l| s(l)).collect::<Vec<_>>().join("\n");
    }
    let has_label = block
        .get(2)
        .is_some_and(|r| split_table_row(r).len() == headers.len() + 1);
    let mut groups = Vec::new();
    for (index, row) in block[2..].iter().enumerate() {
        let cells = split_table_row(row);
        let (heading, mut data) = if has_label {
            let heading = cells
                .first()
                .filter(|c| !c.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Row {}", index + 1));
            (heading, cells.into_iter().skip(1).collect::<Vec<_>>())
        } else {
            let heading = cells
                .iter()
                .find(|c| !c.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Row {}", index + 1));
            (heading, cells)
        };
        data.resize(headers.len(), String::new());
        let mut lines = vec![format!("**{}**", heading)];
        for (header, value) in headers.iter().zip(data.iter()) {
            if has_label || value != &heading {
                lines.push(format!("• {header}: {value}"));
            }
        }
        groups.push(lines.join("\n"));
    }
    groups.join("\n\n")
}

fn wrap_markdown_tables(text: &[char]) -> T {
    if !text.contains(&'|') || !text.contains(&'-') {
        return text.to_vec();
    }
    let string = s(text);
    let raw: Vec<T> = string.split('\n').map(t).collect();
    let mut out: Vec<String> = Vec::new();
    let mut in_fence = false;
    let mut i = 0;
    while i < raw.len() {
        let line = &raw[i];
        let fence_line = line
            .iter()
            .skip_while(|c| is_ws(**c))
            .take(3)
            .copied()
            .collect::<T>()
            == t("```");
        in_fence ^= fence_line;
        if !in_fence
            && !fence_line
            && line.contains(&'|')
            && i + 1 < raw.len()
            && is_table_separator(&raw[i + 1])
        {
            let mut j = i + 2;
            while j < raw.len() && raw[j].contains(&'|') {
                j += 1;
            }
            out.push(render_table_block(&raw[i..j]));
            i = j;
        } else {
            out.push(s(line));
            i += 1;
        }
    }
    t(&out.join("\n"))
}

// ── Rich-message code regions (plugins/platforms/telegram/rich_code_regions.py) ──

fn line_spans(x: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in x.iter().enumerate() {
        if *c == '\n' {
            out.push((start, i));
            start = i + 1;
        }
    }
    out.push((start, x.len()));
    out
}

fn skip_block_prefix(x: &[char], mut i: usize, end: usize) -> usize {
    loop {
        let before = i;
        while i < end && (x[i] == ' ' || x[i] == '\t') {
            i += 1;
        }
        if i < end && x[i] == '>' {
            i += 1;
            continue;
        }
        if i < end
            && matches!(x[i], '-' | '+' | '*')
            && i + 1 < end
            && (x[i + 1] == ' ' || x[i + 1] == '\t')
        {
            i += 2;
            continue;
        }
        if i < end && x[i].is_ascii_digit() {
            let digits = i;
            while i < end && x[i].is_ascii_digit() {
                i += 1;
            }
            if i < end
                && matches!(x[i], '.' | ')')
                && i + 1 < end
                && (x[i + 1] == ' ' || x[i + 1] == '\t')
            {
                i += 2;
                continue;
            }
            i = digits;
        }
        if i == before {
            return i;
        }
    }
}

/// Returns (fence char, width, fence start) when a fence opens at `i`.
fn fence_open(x: &[char], i: usize, end: usize) -> Option<(char, usize, usize)> {
    let p = skip_block_prefix(x, i, end);
    if p >= end {
        return None;
    }
    let ch = x[p];
    if ch != '`' && ch != '~' {
        return None;
    }
    let mut e = p;
    while e < end && x[e] == ch {
        e += 1;
    }
    let width = e - p;
    if width < 3 {
        return None;
    }
    if ch == '`' && find_char(x, '`', e, end).is_some() {
        return None; // (?![^`\n]*`)
    }
    Some((ch, width, p))
}

/// Returns (fence char, width) when the line is a closing fence.
fn fence_close(x: &[char], start: usize, end: usize) -> Option<(char, usize)> {
    let p = skip_block_prefix(x, start, end);
    if p >= end || (x[p] != '`' && x[p] != '~') {
        return None;
    }
    let ch = x[p];
    let mut e = p;
    while e < end && x[e] == ch {
        e += 1;
    }
    if e - p < 3 {
        return None;
    }
    let mut e2 = e;
    while e2 < end && (x[e2] == ' ' || x[e2] == '\t') {
        e2 += 1;
    }
    if e2 < end && x[e2] == '\r' {
        e2 += 1;
    }
    (e2 == end).then_some((ch, e - p))
}

fn leadin_fence(x: &[char], start: usize, end: usize) -> Option<(char, usize, usize)> {
    let mut i = start;
    while i < end {
        if eq_at(x, i, "```") {
            return None; // tempered prefix: an earlier ``` disqualifies the line
        }
        if x[i] == '`' {
            let p = i;
            while i < end && x[i] == '`' {
                i += 1;
            }
            let width = i - p;
            if width < 3 {
                continue;
            }
            let mut j = i;
            while j < end && x[j] != '`' && !is_ws(x[j]) {
                j += 1;
            }
            while j < end && (x[j] == ' ' || x[j] == '\t') {
                j += 1;
            }
            if j < end && x[j] == '\r' {
                j += 1;
            }
            if j == end {
                return Some(('`', width, p));
            }
            continue;
        }
        i += 1;
    }
    None
}

fn widest_closer_after(lines: &[(usize, usize)], x: &[char]) -> Vec<usize> {
    let mut widest = 0;
    let mut out = vec![0; lines.len()];
    for i in (0..lines.len()).rev() {
        out[i] = widest;
        if let Some((ch, width)) = fence_close(x, lines[i].0, lines[i].1) {
            if ch == '`' {
                widest = widest.max(width);
            }
        }
    }
    out
}

fn block_regions(x: &[char]) -> Vec<(usize, usize)> {
    let lines = line_spans(x);
    let mut regions = Vec::new();
    let mut fence: Option<(char, usize, usize)> = None;
    let mut indented: Option<usize> = None;
    let mut prev_blank = true;
    let mut in_list = false;
    let mut closer_after: Option<Vec<usize>> = None;
    for (i, &(start, end)) in lines.iter().enumerate() {
        let line = &x[start..end];
        if let Some((ch, width, fstart)) = fence {
            if let Some((c2, w2)) = fence_close(x, start, end) {
                if ch == c2 && w2 >= width {
                    regions.push((fstart, end));
                    fence = None;
                    prev_blank = false;
                    continue;
                }
            }
            continue;
        }
        let blank = trim(line).is_empty();
        if let Some(ind) = indented {
            if !blank
                && !(line.first() == Some(&' ') && line.iter().take(4).all(|c| *c == ' ')
                    || line.iter().take(4).any(|c| *c == '\t'))
            {
                regions.push((ind, start - 1));
                indented = None;
            }
        }
        let mut opened = fence_open(x, start, end);
        if opened.is_none() {
            if let Some((ch, width, pos)) = leadin_fence(x, start, end) {
                if closer_after.is_none() {
                    closer_after = Some(widest_closer_after(&lines, x));
                }
                if closer_after.as_ref().unwrap()[i] >= width {
                    opened = Some((ch, width, pos));
                }
            }
        }
        if indented.is_none() {
            if let Some((ch, width, pos)) = opened {
                fence = Some((ch, width, pos));
                continue;
            }
        }
        let indented_match = line.iter().take(4).all(|c| *c == ' ') && line.len() >= 4
            || line.iter().take(4).any(|c| *c == '\t');
        if indented.is_none() && !blank && prev_blank && !in_list && indented_match {
            indented = Some(start);
        } else if !blank && indented.is_none() {
            let p = skip_block_prefix(x, start, end);
            in_list = (p < end && matches!(x[p], '-' | '+' | '*'))
                || (in_list && matches!(line.first(), Some(' ') | Some('\t')));
        }
        prev_blank = blank;
    }
    if let Some((_, _, fstart)) = fence {
        regions.push((fstart, x.len()));
    } else if let Some(ind) = indented {
        regions.push((ind, x.len()));
    }
    regions
}

fn html_code_open(x: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut i = lo;
    while i < hi {
        if x[i] == '<' {
            let name = if eq_ci_at(x, i + 1, "pre") {
                Some("pre")
            } else if eq_ci_at(x, i + 1, "code") {
                Some("code")
            } else {
                None
            };
            if let Some(n) = name {
                let after = i + 1 + n.len();
                if after < hi && !is_word(x[after]) {
                    if let Some(e) = find_char(x, '>', after, hi) {
                        if !x[after..e].contains(&'<') && !x[after..e].contains(&'\n') {
                            out.push((i, e + 1, n.to_ascii_lowercase()));
                            i = e + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn html_code_closes(x: &[char], lo: usize, hi: usize) -> HashMap<String, Vec<usize>> {
    let mut out: HashMap<String, Vec<usize>> = HashMap::new();
    let mut i = lo;
    while i + 3 < hi {
        if x[i] == '<' && x[i + 1] == '/' {
            let mut matched = false;
            for name in ["pre", "code"] {
                if eq_ci_at(x, i + 2, name) {
                    let after = i + 2 + name.len();
                    let mut j = after;
                    while j < hi && (x[j] == ' ' || x[j] == '\t') {
                        j += 1;
                    }
                    if j < hi && x[j] == '>' {
                        out.entry(name.to_string()).or_default().push(i);
                        i = j + 1;
                        matched = true;
                        break;
                    }
                }
            }
            if !matched {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn inline_regions(x: &[char], lo: usize, hi: usize, html: bool) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut i = lo;
    while i < hi {
        if x[i] == '`' {
            let start = i;
            while i < hi && x[i] == '`' {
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
        if x[i] == '\n' {
            let mut j = i + 1;
            while j < hi && (x[j] == ' ' || x[j] == '\t') {
                j += 1;
            }
            if j < hi && x[j] == '\n' {
                blanks.push(i);
                i = j;
            }
        }
        i += 1;
    }
    let closes = html_code_closes(x, lo, hi);
    let opens = if html {
        html_code_open(x, lo, hi)
    } else {
        Vec::new()
    };
    let mut regions = Vec::new();
    let (mut pos, mut k, mut h) = (lo, 0, 0);
    while k < runs.len() || h < opens.len() {
        if h < opens.len() && (k == runs.len() || opens[h].0 < runs[k].0) {
            let (start, open_end, name) = opens[h].clone();
            h += 1;
            if start < pos {
                continue;
            }
            let ends = closes.get(&name).cloned().unwrap_or_default();
            let j = bisect_left(&ends, open_end);
            if j < ends.len() {
                let end = find_char(x, '>', ends[j], x.len())
                    .map(|p| p + 1)
                    .unwrap_or(hi);
                regions.push((start, end));
                pos = end;
            }
            continue;
        }
        let (a, b) = runs[k];
        k += 1;
        if a < pos {
            continue;
        }
        let same = by_width.get(&(b - a)).cloned().unwrap_or_default();
        let j = bisect_left(&same, k);
        if j == same.len() {
            continue;
        }
        let (close_start, close_end) = runs[same[j]];
        let bi = bisect_left(&blanks, b);
        if bi < blanks.len() && blanks[bi] < close_start {
            continue;
        }
        regions.push((a, close_end));
        pos = close_end;
        k = same[j] + 1;
    }
    regions
}

fn rich_code_regions(x: &[char], html: bool) -> Vec<(usize, usize)> {
    let mut regions = Vec::new();
    let mut pos = 0;
    let mut blocks = block_regions(x);
    blocks.push((x.len(), x.len()));
    for (start, end) in blocks {
        regions.extend(inline_regions(x, pos, start, html));
        if end > start {
            regions.push((start, end));
        }
        pos = end;
    }
    regions
}

fn map_outside_code(text: &[char], transform: &mut dyn FnMut(&[char]) -> T, html: bool) -> T {
    let mut out = T::new();
    let mut pos = 0;
    for (start, end) in rich_code_regions(text, html) {
        out.extend_from_slice(&transform(&text[pos..start]));
        out.extend_from_slice(&text[start..end]);
        pos = end;
    }
    out.extend_from_slice(&transform(&text[pos..]));
    out
}

// ── LaTeX macros (plugins/platforms/telegram/telegram_latex.py) ──

fn macro_symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "to" | "rightarrow" => "→",
        "leftarrow" | "gets" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" => "⇔",
        "longrightarrow" => "⟶",
        "longleftarrow" => "⟵",
        "Longrightarrow" => "⟹",
        "Longleftarrow" => "⟸",
        "implies" => "⟹",
        "iff" => "⟺",
        "mapsto" => "↦",
        "uparrow" => "↑",
        "downarrow" => "↓",
        "nearrow" => "↗",
        "searrow" => "↘",
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "neq" | "ne" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "sim" => "∼",
        "simeq" => "≃",
        "cong" => "≅",
        "propto" => "∝",
        "ll" => "≪",
        "gg" => "≫",
        "perp" | "bot" => "⊥",
        "parallel" => "∥",
        "times" => "×",
        "div" => "÷",
        "pm" => "±",
        "mp" => "∓",
        "cdot" => "·",
        "circ" => "∘",
        "bullet" => "•",
        "star" => "⋆",
        "oplus" => "⊕",
        "otimes" => "⊗",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subset" => "⊂",
        "supset" => "⊃",
        "subseteq" => "⊆",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "forall" => "∀",
        "exists" => "∃",
        "nexists" => "∄",
        "emptyset" | "varnothing" => "∅",
        "setminus" => "∖",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "neg" | "lnot" => "¬",
        "top" => "⊤",
        "infty" => "∞",
        "partial" => "∂",
        "nabla" => "∇",
        "sum" => "∑",
        "prod" => "∏",
        "int" => "∫",
        "oint" => "∮",
        "sqrt" => "√",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "vartheta" => "ϑ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" => "π",
        "rho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" | "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "ldots" | "dots" => "…",
        "cdots" => "⋯",
        "langle" => "⟨",
        "rangle" => "⟩",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "angle" => "∠",
        "hbar" => "ℏ",
        "ell" => "ℓ",
        "aleph" => "ℵ",
        "dagger" => "†",
        "checkmark" => "✓",
        "degree" => "°",
        _ => return None,
    })
}

/// Longest known macro name after `pos` (backslash included in the match).
fn macro_at(x: &[char], pos: usize) -> Option<(&'static str, &'static str, usize)> {
    if pos >= x.len() || x[pos] != '\\' {
        return None;
    }
    let rest: String = x[pos + 1..].iter().take(40).collect();
    let mut best: Option<(&'static str, &'static str, usize)> = None;
    // Longest name wins, as the sorted regex alternation does.
    const NAMES: &[&str] = &[
        "rightarrow",
        "leftarrow",
        "leftrightarrow",
        "Longrightarrow",
        "Longleftarrow",
        "longrightarrow",
        "longleftarrow",
        "Leftrightarrow",
        "Rightarrow",
        "Leftarrow",
        "downarrow",
        "uparrow",
        "nearrow",
        "searrow",
        "mapsto",
        "implies",
        "subseteq",
        "supseteq",
        "notin",
        "emptyset",
        "varnothing",
        "setminus",
        "varepsilon",
        "vartheta",
        "varphi",
        "cdots",
        "langle",
        "rangle",
        "lceil",
        "rceil",
        "lfloor",
        "rfloor",
        "checkmark",
        "approx",
        "equiv",
        "simeq",
        "propto",
        "parallel",
        "bullet",
        "otimes",
        "oplus",
        "partial",
        "nabla",
        "infty",
        "Gamma",
        "Delta",
        "Theta",
        "Lambda",
        "Omega",
        "Upsilon",
        "Sigma",
        "alpha",
        "beta",
        "gamma",
        "delta",
        "epsilon",
        "zeta",
        "eta",
        "theta",
        "iota",
        "kappa",
        "lambda",
        "mu",
        "nu",
        "xi",
        "pi",
        "rho",
        "sigma",
        "tau",
        "upsilon",
        "phi",
        "chi",
        "psi",
        "omega",
        "Xi",
        "Pi",
        "Phi",
        "Psi",
        "ldots",
        "dots",
        "angle",
        "hbar",
        "ell",
        "aleph",
        "dagger",
        "degree",
        "leq",
        "geq",
        "neq",
        "sim",
        "cong",
        "ll",
        "gg",
        "perp",
        "times",
        "div",
        "pm",
        "mp",
        "cdot",
        "circ",
        "star",
        "supset",
        "forall",
        "exists",
        "nexists",
        "land",
        "wedge",
        "lor",
        "vee",
        "neg",
        "lnot",
        "prod",
        "oint",
        "sqrt",
        "sum",
        "int",
        "top",
        "bot",
        "le",
        "ge",
        "ne",
        "iff",
        "in",
        "ni",
        "subset",
        "cup",
        "cap",
        "to",
        "gets",
    ];
    for &name in NAMES {
        if rest.starts_with(name) {
            let end = pos + 1 + name.len();
            if end < x.len() && x[end].is_ascii_alphabetic() {
                continue; // (?![A-Za-z])
            }
            if best.is_none_or(|(_, _, b)| name.len() > b - pos - 1) {
                best = Some((name, macro_symbol(name).unwrap(), end));
            }
        }
    }
    best
}

/// `](target)` and bare-address regions, which are never prose for macro mapping.
fn url_spans(x: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < x.len() {
        if x[i] == ']' && i + 1 < x.len() && x[i + 1] == '(' {
            let mut j = i + 2;
            let mut depth = 0usize;
            let mut end = None;
            while j < x.len() && x[j] != '\n' {
                if x[j] == '(' {
                    depth += 1;
                } else if x[j] == ')' {
                    if depth == 0 {
                        end = Some(j + 1);
                        break;
                    }
                    depth -= 1;
                }
                j += 1;
            }
            if let Some(e) = end {
                out.push((i, e));
                i = e;
                continue;
            }
            // Fallback target without nested parentheses.
            if let Some(close) = find_char(x, ')', i + 2, x.len()) {
                if !x[i + 2..close].contains(&'\n') {
                    out.push((i, close + 1));
                    i = close + 1;
                    continue;
                }
            }
        }
        let scheme = if eq_ci_at(x, i, "https://") {
            Some(8)
        } else if eq_ci_at(x, i, "http://") {
            Some(7)
        } else if eq_ci_at(x, i, "ftp://") {
            Some(6)
        } else if eq_ci_at(x, i, "www.") {
            Some(4)
        } else {
            None
        };
        if let Some(n) = scheme {
            let mut j = i + n;
            while j < x.len() && !is_ws(x[j]) && x[j] != '<' && x[j] != '>' {
                j += 1;
            }
            out.push((i, j));
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

fn outside_urls(x: &[char], transform: &dyn Fn(&[char]) -> T) -> T {
    let mut out = T::new();
    let mut pos = 0;
    for (start, end) in url_spans(x) {
        out.extend_from_slice(&transform(&x[pos..start]));
        out.extend_from_slice(&x[start..end]);
        pos = end;
    }
    out.extend_from_slice(&transform(&x[pos..]));
    out
}

fn map_prose_macros(x: &[char]) -> T {
    let mut out = T::new();
    let mut i = 0;
    while i < x.len() {
        let mut run: Vec<(&'static str, &'static str, usize)> = Vec::new();
        let mut at = i;
        if x[at] == '\\'
            && (at == 0
                || !matches!(x[at - 1], c if is_word(c) || matches!(c, ':'|'/'|'\\'|'.'|'~'|'%')))
        {
            while let Some((name, sym, end)) = macro_at(x, at) {
                run.push((name, sym, end));
                at = end;
            }
        }
        let guard = run.last().map(|&(_, _, end)| {
            let next_ok = !(end < x.len() && (x[end].is_ascii_alphabetic() || x[end] == '-'));
            let not_bad_slash = !(end < x.len()
                && x[end] == '\\'
                && end + 1 < x.len()
                && is_word(x[end + 1])
                && macro_at(x, end).is_none());
            next_ok && not_bad_slash
        });
        if !run.is_empty() && guard.unwrap_or(false) {
            for (_, sym, _) in run {
                out.extend(t(sym));
            }
            i = at;
        } else {
            out.push(x[i]);
            i += 1;
        }
    }
    out
}

fn map_macros_in_math(x: &[char]) -> T {
    let mut out = T::new();
    let mut i = 0;
    while i < x.len() {
        if let Some((_, sym, end)) = macro_at(x, i) {
            if i == 0 || x[i - 1] != '\\' {
                out.extend(t(sym));
                i = end;
                continue;
            }
        }
        out.push(x[i]);
        i += 1;
    }
    out
}

fn inline_math_sub(x: &[char]) -> T {
    let mut out = T::new();
    let mut i = 0;
    while i < x.len() {
        if x[i] == '$' && (i == 0 || (!is_word(x[i - 1]) && x[i - 1] != '$' && x[i - 1] != '\\')) {
            let mut close = None;
            let mut j = i + 1;
            while j < x.len() && x[j] != '$' && x[j] != '\n' && j - i <= 120 {
                j += 1;
            }
            if j < x.len() && x[j] == '$' && j > i + 1 && j - i <= 121 {
                let after_ok = j + 1 >= x.len() || (!is_word(x[j + 1]) && x[j + 1] != '$');
                if after_ok {
                    close = Some(j);
                }
            }
            if let Some(end) = close {
                let body = &x[i + 1..end];
                let amount_after = x.get(end + 1).is_some_and(|c| c.is_ascii_digit())
                    || (x.get(end + 1).is_some_and(|c| *c == ' ' || *c == '\t')
                        && x.get(end + 2).is_some_and(|c| c.is_ascii_digit()));
                let amount = body.first().is_some_and(|c| c.is_ascii_digit()) && amount_after;
                if amount {
                    out.push('$');
                    i += 1;
                    continue;
                }
                let mut has_macro = false;
                let mut k = 0;
                while k < body.len() {
                    if let Some((_, _, e)) = macro_at(body, k) {
                        if k == 0 || body[k - 1] != '\\' {
                            has_macro = true;
                            k = e;
                            continue;
                        }
                    }
                    k += 1;
                }
                if has_macro {
                    let converted = map_macros_in_math(body);
                    if !converted.contains(&'\\') && !converted.contains(&'{') {
                        out.extend_from_slice(trim(&converted));
                    } else {
                        out.push('$');
                        out.extend_from_slice(&converted);
                        out.push('$');
                    }
                    i = end + 1;
                    continue;
                }
            }
        }
        out.push(x[i]);
        i += 1;
    }
    out
}

fn normalize_latex_macros(prose: &[char]) -> T {
    if !prose.contains(&'\\') {
        return prose.to_vec();
    }
    outside_urls(prose, &|part| map_prose_macros(&inline_math_sub(part)))
}

fn map_macros_outside_urls(x: &[char]) -> T {
    if !x.contains(&'\\') {
        return x.to_vec();
    }
    outside_urls(x, &map_prose_macros)
}

fn replace_macros_outside(prose: &[char], kept: &[(usize, usize)]) -> T {
    let mut out = T::new();
    let mut pos = 0;
    for &(start, end) in kept {
        if start < pos || end > prose.len() || start > end {
            continue;
        }
        out.extend_from_slice(&map_macros_outside_urls(&prose[pos..start]));
        out.extend_from_slice(&prose[start..end]);
        pos = end;
    }
    out.extend_from_slice(&map_macros_outside_urls(&prose[pos..]));
    out
}

// ── Rich-message dollar escaping (the possessive _RICH_DOLLAR_RE) ──

fn operator(c: char) -> bool {
    matches!(c, '-' | '+' | '*' | '/' | '^' | '=' | '<' | '>')
}

fn digits_and_dots(x: &[char], mut i: usize) -> usize {
    while i < x.len() && (is_word(x[i]) || x[i] == '.' || x[i] == ',') {
        i += 1;
    }
    i
}

fn tex_command(x: &[char], i: usize) -> Option<usize> {
    if i >= x.len() || x[i] != '\\' {
        return None;
    }
    if i + 1 < x.len() && x[i + 1].is_ascii_alphabetic() {
        let mut j = i + 2;
        while j < x.len() && x[j].is_ascii_alphabetic() {
            j += 1;
        }
        return Some(j);
    }
    if i + 1 < x.len() && !is_ws(x[i + 1]) && x[i + 1] != '$' {
        return Some(i + 2);
    }
    None
}

/// Spans `(start, end, keep)` of the rich-dollar regex; `keep=true` spans are
/// real math or an escaped dollar and are left verbatim.
fn rich_dollar_spans(x: &[char]) -> Vec<(usize, usize, bool)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < x.len() {
        if x[i] == '\\' && i + 1 < x.len() && x[i + 1] == '$' {
            out.push((i, i + 2, true));
            i += 2;
            continue;
        }
        if x[i] != '$' {
            i += 1;
            continue;
        }
        // Display math $$ ... $$ within one stretch of prose.
        if i + 1 < x.len() && x[i + 1] == '$' {
            let mut j = i + 2;
            let mut closed = None;
            while j < x.len() {
                if x[j] == '$' && j + 1 < x.len() && x[j + 1] == '$' {
                    closed = Some(j + 2);
                    break;
                }
                if x[j] == '$' {
                    if escaped_at(x, j)
                        || (j + 1 < x.len() && (x[j + 1] == '$' || x[j + 1].is_ascii_digit()))
                    {
                        break;
                    }
                } else if x[j] == '`' {
                    break;
                } else if x[j] == '\n' {
                    let mut k = j + 1;
                    while k < x.len() && matches!(x[k], ' ' | '\t' | '>') {
                        k += 1;
                    }
                    if k >= x.len() || x[k] == '\n' {
                        break;
                    }
                }
                j += 1;
            }
            if let Some(end) = closed {
                out.push((i, end, true));
                i = end;
                continue;
            }
        }
        let plain_guard = i == 0 || (!is_word(x[i - 1]) && x[i - 1] != '$' && x[i - 1] != '\\');
        // Inline math $...$ (non digit-led).
        if plain_guard
            && i + 1 < x.len()
            && !x[i + 1].is_ascii_digit()
            && !is_ws(x[i + 1])
            && x[i + 1] != '$'
        {
            let mut j = i + 1;
            let mut body_end = None;
            while j < x.len() {
                if x[j] == '\n' {
                    break;
                }
                if x[j] == '$' {
                    if j > i + 1
                        && !is_ws(x[j - 1])
                        && !(j + 1 < x.len() && x[j + 1].is_ascii_digit())
                    {
                        body_end = Some(j);
                    }
                    break;
                }
                if x[j] == '\\' {
                    if j + 1 >= x.len() || x[j + 1] == '\n' {
                        break;
                    }
                    j += 2;
                    continue;
                }
                j += 1;
            }
            if let Some(end) = body_end {
                out.push((i, end + 1, true));
                i = end + 1;
                continue;
            }
        }
        if !plain_guard || i + 1 >= x.len() || !x[i + 1].is_ascii_digit() {
            // Currency: a lone $ before an amount, or after an uppercase prefix.
            let currency = (i == 0 || (x[i - 1] != '\\' && x[i - 1] != '$'))
                && i + 1 < x.len()
                && x[i + 1] != '$'
                && x[i + 1].is_ascii_digit()
                || (i > 0 && x[i - 1].is_ascii_uppercase())
                    && (i + 1 < x.len()
                        && (x[i + 1].is_ascii_digit()
                            || ((x[i + 1] == ' ' || x[i + 1] == '\t')
                                && x.get(i + 2).is_some_and(|c| c.is_ascii_digit()))));
            if currency {
                out.push((i, i + 1, false));
            }
            i += 1;
            continue;
        }
        let j = digits_and_dots(x, i + 1);
        // Digit-led formula with an operator or TeX command.
        if j < x.len() && (operator(x[j]) || tex_command(x, j).is_some()) {
            let mut k = j;
            loop {
                if k >= x.len() {
                    break;
                }
                if let Some(e) = tex_command(x, k) {
                    k = e;
                    continue;
                }
                let c = x[k];
                if is_word(c)
                    || matches!(
                        c,
                        '.' | ','
                            | '('
                            | ')'
                            | '{'
                            | '}'
                            | '^'
                            | '_'
                            | '+'
                            | '*'
                            | '/'
                            | '='
                            | '<'
                            | '>'
                            | '-'
                    )
                {
                    k += 1;
                    continue;
                }
                break;
            }
            if k < x.len()
                && x[k] == '$'
                && k > j
                && !operator(x[k - 1])
                && !(k + 1 < x.len() && (is_word(x[k + 1]) || x[k + 1] == '$'))
            {
                out.push((i, k + 1, true));
                i = k + 1;
                continue;
            }
        }
        // Tight numeric formula $4$ / $3.5$.
        if j < x.len()
            && x[j] == '$'
            && x[j - 1] != '.'
            && x[j - 1] != ','
            && !(j + 1 < x.len() && (is_word(x[j + 1]) || x[j + 1] == '$'))
        {
            out.push((i, j + 1, true));
            i = j + 1;
            continue;
        }
        // Spaced numeric formula: a non-word symbol before the closing $ proves
        // the span is math, not a pair of amounts.
        let lookahead = (i + 1..x.len())
            .take_while(|&p| x[p] != '$' && x[p] != '\n')
            .any(|p| {
                x[p] == '\\'
                    || (!is_word(x[p]) && !is_ws(x[p]) && x[p] != '.' && x[p] != ',' && x[p] != '`')
            });
        if lookahead {
            let mut k = i + 1;
            let mut ok = true;
            while k < x.len() && x[k] != '$' {
                if x[k] == '\n' || x[k] == '`' {
                    ok = false;
                    break;
                }
                if let Some(e) = tex_command(x, k) {
                    k = e;
                    // TeX arguments { ... } may hold words.
                    while k < x.len() && x[k] == '{' {
                        if let Some(close) = find_char(x, '}', k + 1, x.len()) {
                            if x[k + 1..close]
                                .iter()
                                .any(|c| matches!(c, '$' | '\n' | '\\' | '{'))
                            {
                                ok = false;
                                break;
                            }
                            k = close + 1;
                        } else {
                            ok = false;
                            break;
                        }
                    }
                    if !ok {
                        break;
                    }
                    continue;
                }
                let c = x[k];
                if !is_word(c) || c == '_' || c.is_ascii_digit() {
                    k += 1;
                    continue;
                }
                if c.is_alphabetic() && !x.get(k + 1).is_some_and(|n| n.is_alphabetic()) {
                    k += 1;
                    continue;
                }
                ok = false;
                break;
            }
            if ok
                && k < x.len()
                && x[k] == '$'
                && k > i + 1
                && !operator(x[k - 1])
                && !is_ws(x[k - 1])
                && !(k + 1 < x.len()
                    && (is_word(x[k + 1])
                        || x[k + 1] == '$'
                        || (matches!(x[k + 1], ' ' | '\t')
                            && x.get(k + 2).is_some_and(|c| c.is_ascii_digit()))))
            {
                out.push((i, k + 1, true));
                i = k + 1;
                continue;
            }
        }
        let currency = (i == 0 || (x[i - 1] != '\\' && x[i - 1] != '$'))
            && i + 1 < x.len()
            && x[i + 1] != '$'
            && x[i + 1].is_ascii_digit();
        if currency {
            out.push((i, i + 1, false));
        }
        i += 1;
    }
    out
}

fn escape_prose_dollars(prose: &[char]) -> T {
    if !prose.contains(&'$') {
        return prose.to_vec();
    }
    let mut out = T::new();
    let mut pos = 0;
    for (start, end, keep) in rich_dollar_spans(prose) {
        out.extend_from_slice(&prose[pos..start]);
        if !keep {
            out.push('\\');
        }
        out.extend_from_slice(&prose[start..end]);
        pos = end;
    }
    out.extend_from_slice(&prose[pos..]);
    out
}

/// Escape currency `$` for `sendRichMessage` markdown; math, code and `\$` stay.
pub fn escape_rich_currency_dollars(text: &str) -> String {
    s(&map_outside_code(&t(text), &mut escape_prose_dollars, true))
}

fn bracket_math_spans(prose: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < prose.len() {
        if prose[i] == '\\' && matches!(prose[i + 1], '[' | '(') {
            let close = if prose[i + 1] == '[' { "\\]" } else { "\\)" };
            if let Some(j) = find_pat(prose, close, i + 2, prose.len()) {
                out.push((i, j + 2));
                i = j + 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn rich_latex_prose(prose: &[char]) -> T {
    if !prose.contains(&'\\') {
        return prose.to_vec();
    }
    let mut spans: Vec<(usize, usize)> = rich_dollar_spans(prose)
        .into_iter()
        .filter(|(_, _, keep)| *keep)
        .map(|(a, b, _)| (a, b))
        .collect();
    spans.extend(bracket_math_spans(prose));
    spans.sort_by_key(|&(a, b)| (a, b));
    replace_macros_outside(prose, &spans)
}

/// Bare LaTeX macros in rich-message prose become Unicode; math and code stay.
pub fn normalize_rich_latex(text: &str) -> String {
    s(&map_outside_code(&t(text), &mut rich_latex_prose, true))
}

// ── Emphasis pairing (CommonMark-like rules, rendered as MarkdownV2 entities) ──

const EQ: &str = "\u{0}EQ\u{0}";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Bold,
    Italic,
}

impl Kind {
    fn mark(self) -> char {
        match self {
            Kind::Bold => '*',
            Kind::Italic => '_',
        }
    }
}

#[derive(Clone)]
struct StarTok {
    start: usize,
    end: usize,
    can_open: bool,
    can_close: bool,
    remaining: usize,
    opens: Vec<(Kind, usize)>,
    closes: Vec<(Kind, usize)>,
}

enum Tok {
    Text(T),
    Delim(StarTok),
}

fn star_token(x: &[char], start: usize, end: usize) -> Option<StarTok> {
    let mut slash = start;
    while slash > 0 && x[slash - 1] == '\\' {
        slash -= 1;
    }
    let mut start = start;
    if (start - slash) % 2 == 1 {
        start += 1;
        if start == end {
            return None;
        }
    }
    let before = start.checked_sub(1).map(|i| x[i]);
    let after = x.get(end).copied();
    Some(StarTok {
        start,
        end,
        can_open: after.is_some_and(|c| !is_ws(c)),
        can_close: before.is_some_and(|c| !is_ws(c)),
        remaining: end - start,
        opens: Vec::new(),
        closes: Vec::new(),
    })
}

fn line_begins_quote(x: &[char], start: usize) -> bool {
    eq_at(x, start, EQ) || eq_at(x, start, ">")
}
fn bordering_quote_newline(x: &[char], pos: usize, line_start: usize) -> bool {
    line_begins_quote(x, line_start) || line_begins_quote(x, pos + 1)
}

struct SpanEdges {
    newlines: Vec<usize>,
    blank_starts: Vec<usize>,
    quote_edges: Vec<usize>,
}

impl SpanEdges {
    fn new(x: &[char]) -> Self {
        let newlines: Vec<usize> = x
            .iter()
            .enumerate()
            .filter(|(_, c)| **c == '\n')
            .map(|(i, _)| i)
            .collect();
        let blank_starts: Vec<usize> = newlines
            .iter()
            .copied()
            .filter(|&p| x.get(p + 1) == Some(&'\n'))
            .collect();
        let mut quote_edges = Vec::new();
        let mut line_start = 0;
        for &pos in &newlines {
            if bordering_quote_newline(x, pos, line_start) {
                quote_edges.push(pos);
            }
            line_start = pos + 1;
        }
        Self {
            newlines,
            blank_starts,
            quote_edges,
        }
    }
    fn has_newline(&self, start: usize, end: usize) -> bool {
        let i = bisect_left(&self.newlines, start);
        i < self.newlines.len() && self.newlines[i] < end
    }
    fn has_blank_line(&self, start: usize, end: usize) -> bool {
        let i = bisect_left(&self.blank_starts, start);
        i < self.blank_starts.len() && self.blank_starts[i] + 2 <= end
    }
    fn crosses_quote_edge(&self, start: usize, end: usize) -> bool {
        let i = bisect_left(&self.quote_edges, start);
        i < self.quote_edges.len() && self.quote_edges[i] < end
    }
}

fn crosses_quote_edge(x: &[char], start: usize, end: usize) -> bool {
    let Some(mut pos) = find_char(x, '\n', start, end) else {
        return false; // a one-line span never scans the message prefix
    };
    let mut line_start = rfind_char(x, '\n', 0, start).map_or(0, |p| p + 1);
    while pos < end {
        if bordering_quote_newline(x, pos, line_start) {
            return true;
        }
        line_start = pos + 1;
        pos = match find_char(x, '\n', line_start, end) {
            Some(p) => p,
            None => break,
        };
    }
    false
}

#[derive(Clone)]
enum Undo {
    Bottoms(HashMap<(i32, bool), isize>),
    Stars {
        idx: usize,
        val: usize,
    },
    Near {
        slot: usize,
        val: isize,
    },
    Stack {
        keep: usize,
        stack: Vec<usize>,
        near: Vec<isize>,
    },
}

struct StarPairing {
    tokens: Vec<Tok>,
    edges: SpanEdges,
    stack: Vec<usize>,
    near2: Vec<isize>,
    bottoms: HashMap<(i32, bool), isize>,
}

impl StarPairing {
    fn new(tokens: Vec<Tok>, x: &[char]) -> Self {
        Self {
            tokens,
            edges: SpanEdges::new(x),
            stack: Vec::new(),
            near2: Vec::new(),
            bottoms: HashMap::new(),
        }
    }

    fn delim(&self, idx: usize) -> &StarTok {
        match &self.tokens[idx] {
            Tok::Delim(d) => d,
            Tok::Text(_) => unreachable!(),
        }
    }

    fn feed(&mut self, idx: usize) -> Vec<(Kind, usize)> {
        let mut tok = self.delim(idx).clone();
        let mut ignored = Vec::new();
        let pairs = self.close(&mut tok, 0, &mut ignored, Some(idx), false);
        if let Tok::Delim(d) = &mut self.tokens[idx] {
            *d = tok.clone();
        }
        if tok.remaining > 0 && tok.can_open {
            self.stack.push(idx);
            let near = if tok.remaining >= 2 {
                (self.stack.len() - 1) as isize
            } else {
                self.near2.last().copied().unwrap_or(-1)
            };
            self.near2.push(near);
        }
        pairs
    }

    fn probe(&mut self, tok: &mut StarTok, journal: &mut Vec<Undo>) -> Vec<(Kind, usize)> {
        journal.push(Undo::Bottoms(self.bottoms.clone()));
        let lowest = self.stack.len().saturating_sub(8);
        self.close(tok, lowest, journal, None, true)
    }

    fn rollback(&mut self, journal: &mut Vec<Undo>) {
        for undo in journal.drain(..).rev() {
            match undo {
                Undo::Bottoms(old) => self.bottoms = old,
                Undo::Stars { idx, val } => {
                    if let Tok::Delim(d) = &mut self.tokens[idx] {
                        d.remaining = val;
                    }
                }
                Undo::Near { slot, val } => self.near2[slot] = val,
                Undo::Stack { keep, stack, near } => {
                    self.stack.extend(stack);
                    self.near2.extend(near);
                    let _ = keep;
                }
            }
        }
    }

    fn cut(&mut self, keep: usize, journal: &mut Vec<Undo>, probing: bool) {
        if probing && keep < self.stack.len() {
            journal.push(Undo::Stack {
                keep,
                stack: self.stack[keep..].to_vec(),
                near: self.near2[keep..].to_vec(),
            });
        }
        self.stack.truncate(keep);
        self.near2.truncate(keep);
    }

    fn close(
        &mut self,
        tok: &mut StarTok,
        lowest: usize,
        journal: &mut Vec<Undo>,
        record: Option<usize>,
        probing: bool,
    ) -> Vec<(Kind, usize)> {
        let mut pairs = Vec::new();
        while tok.can_close && tok.remaining > 0 && self.stack.len() > lowest {
            let Some(depth) = self.pick_opener(tok, lowest) else {
                break;
            };
            self.cut(depth + 1, journal, probing);
            let opener_idx = *self.stack.last().unwrap();
            let (o_remaining, o_can_open, o_start, o_end) = {
                let d = self.delim(opener_idx);
                (d.remaining, d.can_open, d.start, d.end)
            };
            let use_n = if o_remaining >= 2 && tok.remaining >= 2 {
                2
            } else {
                1
            };
            let kind = if use_n == 2 { Kind::Bold } else { Kind::Italic };
            pairs.push((kind, opener_idx));
            if !probing {
                if let Some(idx) = record {
                    if let Tok::Delim(d) = &mut self.tokens[opener_idx] {
                        d.opens.push((kind, idx));
                    }
                    tok.closes.push((kind, opener_idx));
                }
            } else {
                journal.push(Undo::Stars {
                    idx: opener_idx,
                    val: o_remaining,
                });
            }
            if let Tok::Delim(d) = &mut self.tokens[opener_idx] {
                d.remaining -= use_n;
            }
            tok.remaining -= use_n;
            let new_remaining = self.delim(opener_idx).remaining;
            if new_remaining == 0 {
                let keep = self.stack.len() - 1;
                self.cut(keep, journal, probing);
            } else if new_remaining < 2 {
                if probing && !self.near2.is_empty() {
                    let slot = self.near2.len() - 1;
                    journal.push(Undo::Near {
                        slot,
                        val: self.near2[slot],
                    });
                }
                let last = self.near2.len() - 1;
                self.near2[last] = if self.near2.len() > 1 {
                    self.near2[self.near2.len() - 2]
                } else {
                    -1
                };
            }
            let _ = (o_can_open, o_start, o_end);
        }
        pairs
    }

    fn rule_of_three_refuses(opener: &StarTok, closer: &StarTok) -> bool {
        let o_len = opener.end - opener.start;
        let c_len = closer.end - closer.start;
        (opener.can_close || closer.can_open)
            && (o_len + c_len).is_multiple_of(3)
            && (!o_len.is_multiple_of(3) || !c_len.is_multiple_of(3))
    }

    fn span_allows(&self, opener: &StarTok, closer: &StarTok) -> bool {
        if opener.remaining >= 2 && closer.remaining >= 2 {
            !(self.edges.has_blank_line(opener.end, closer.start)
                || self.edges.crosses_quote_edge(opener.end, closer.start))
        } else {
            !self.edges.has_newline(opener.end, closer.start)
        }
    }

    fn pick_opener(&mut self, closer: &StarTok, lowest: usize) -> Option<usize> {
        let key = (((closer.end - closer.start) % 3) as i32, closer.can_open);
        let floor = self.bottoms.get(&key).copied().unwrap_or(-1);
        let mut nearest = None;
        let mut complete = lowest == 0;
        for depth in (lowest..self.stack.len()).rev() {
            let idx = self.stack[depth];
            if (idx as isize) <= floor {
                complete = true;
                break;
            }
            if !Self::rule_of_three_refuses(self.delim(idx), closer) {
                nearest = Some(depth);
                break;
            }
        }
        if nearest.is_none() {
            if complete {
                if let Some(&last) = self.stack.last() {
                    // A failed search is walked once for the same closer class.
                    self.bottoms.insert(key, last as isize);
                }
            }
            return None;
        }
        let nearest = nearest.unwrap();
        let mut candidates = vec![nearest];
        if closer.end - closer.start == closer.remaining
            && closer.remaining == 2
            && self.delim(self.stack[nearest]).remaining < 2
            && self.near2[nearest] >= 0
        {
            let double = self.near2[nearest] as usize;
            if double < lowest {
                return None;
            }
            if !Self::rule_of_three_refuses(self.delim(self.stack[double]), closer) {
                candidates.insert(0, double);
            }
        }
        candidates
            .into_iter()
            .find(|&d| self.span_allows(self.delim(self.stack[d]), closer))
    }
}

fn emphasis_marks(tok: &StarTok, depth: &[usize; 2]) -> (Vec<Kind>, Vec<Kind>) {
    let slot = |k: Kind| if k == Kind::Bold { 0 } else { 1 };
    let mut closes: Vec<Kind> = tok.closes.iter().map(|(k, _)| *k).collect();
    let mut opens: Vec<Kind> = tok.opens.iter().rev().map(|(k, _)| *k).collect();
    for kind in [Kind::Bold, Kind::Italic] {
        if closes.last() == Some(&kind)
            && opens.first() == Some(&kind)
            && closes.iter().filter(|k| **k == kind).count() == depth[slot(kind)]
        {
            closes.retain(|k| *k != kind);
            opens.retain(|k| *k != kind);
        }
    }
    (closes, opens)
}

fn render_emphasis(tokens: Vec<Tok>, stash: &mut Stash, escape: &dyn Fn(&[char]) -> T) -> T {
    let mut depth = [0usize; 2];
    let mut parts: Vec<T> = Vec::new();
    let mut group: Option<T> = None;
    let emit_literal = |parts: &mut Vec<T>, group: &mut Option<T>, value: &[char]| {
        if let Some(g) = group {
            g.extend_from_slice(&escape(value));
        } else {
            parts.push(value.to_vec());
        }
    };
    for tok in tokens {
        match tok {
            Tok::Text(value) => emit_literal(&mut parts, &mut group, &value),
            Tok::Delim(d) => {
                let (closes, opens) = emphasis_marks(&d, &depth);
                for kind in closes {
                    let slot = if kind == Kind::Bold { 0 } else { 1 };
                    depth[slot] -= 1;
                    if depth[slot] == 0 {
                        group.as_mut().unwrap().push(kind.mark());
                    }
                }
                if group.is_some() && depth.iter().all(|d| *d == 0) {
                    parts.push(stash.put(group.take().unwrap()));
                    group = None;
                }
                emit_literal(&mut parts, &mut group, &vec!['*'; d.remaining]);
                for kind in opens {
                    if group.is_none() {
                        group = Some(T::new());
                    }
                    let slot = if kind == Kind::Bold { 0 } else { 1 };
                    if depth[slot] == 0 {
                        group.as_mut().unwrap().push(kind.mark());
                    }
                    depth[slot] += 1;
                }
            }
        }
    }
    let mut out = T::new();
    for part in parts {
        out.extend_from_slice(&part);
    }
    out
}

fn pair_emphasis(x: &[char]) -> Vec<Tok> {
    let mut tokens = Vec::new();
    let mut pos = 0;
    let mut i = 0;
    while i < x.len() {
        if x[i] == '*' {
            let start = i;
            while i < x.len() && x[i] == '*' {
                i += 1;
            }
            if let Some(tok) = star_token(x, start, i) {
                if tok.start > pos {
                    tokens.push(Tok::Text(x[pos..tok.start].to_vec()));
                }
                tokens.push(Tok::Delim(tok));
                pos = i;
            }
        } else {
            i += 1;
        }
    }
    if pos < x.len() {
        tokens.push(Tok::Text(x[pos..].to_vec()));
    }
    let indexes: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, tok)| matches!(tok, Tok::Delim(_)))
        .map(|(i, _)| i)
        .collect();
    let mut pairing = StarPairing::new(tokens, x);
    for idx in indexes {
        pairing.feed(idx);
    }
    pairing.tokens
}

fn resolve_emphasis(x: &[char], stash: &mut Stash, escape: &dyn Fn(&[char]) -> T) -> T {
    render_emphasis(pair_emphasis(x), stash, escape)
}

// ── Markdown links and bare URLs ──

struct MdLink {
    start: usize,
    end: usize,
    label: (usize, usize),
    target: (usize, usize),
}

fn md_links(x: &[char]) -> Vec<MdLink> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < x.len() {
        if x[i] == '[' {
            if let Some(lb) = find_char(x, ']', i + 1, x.len()) {
                if lb > i + 1 && x.get(lb + 1) == Some(&'(') {
                    let mut j = lb + 2;
                    let mut depth = 0usize;
                    let mut close = None;
                    while j < x.len() {
                        if x[j] == '(' {
                            depth += 1;
                        } else if x[j] == ')' {
                            if depth == 0 {
                                close = Some(j);
                                break;
                            }
                            depth -= 1;
                        }
                        j += 1;
                    }
                    if let Some(e) = close {
                        out.push(MdLink {
                            start: i,
                            end: e + 1,
                            label: (i + 1, lb),
                            target: (lb + 2, e),
                        });
                        i = e + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn scheme_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')
}
fn domain_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-'
}

/// A link target Telegram can actually open: a scheme URL or a bare domain.
pub fn link_target_renders(target: &str) -> bool {
    let target_chars = t(target);
    let target = trim(&target_chars);
    if target.is_empty() {
        return false;
    }
    let mut i;
    if target[0].is_ascii_alphabetic() {
        i = 1;
        while i < target.len() && scheme_char(target[i]) {
            i += 1;
        }
        if target.get(i) == Some(&':')
            && i + 1 < target.len()
            && !is_ws(target[i + 1])
            && target[i + 1] != '@'
            && target[i + 1..].iter().all(|c| !is_ws(*c))
        {
            return true;
        }
    }
    i = 0;
    let mut labels = 0;
    loop {
        let start = i;
        while i < target.len() && domain_char(target[i]) {
            i += 1;
        }
        if i == start {
            return false;
        }
        labels += 1;
        if target.get(i) == Some(&'.') {
            i += 1;
            continue;
        }
        break;
    }
    if labels < 2 {
        return false;
    }
    if i < target.len() {
        if !matches!(target[i], '/' | '?' | '#' | ':') {
            return false;
        }
        if target[i + 1..].iter().any(|c| is_ws(*c)) {
            return false;
        }
    }
    true
}

fn degrade_link(link: &MdLink, x: &[char]) -> T {
    let target = &x[link.target.0..link.target.1];
    let rendered = link_target_renders(&s(target));
    if rendered {
        x[link.start..link.end].to_vec()
    } else {
        x[link.label.0..link.label.1].to_vec()
    }
}

/// `[label](target)` -> `label` when Telegram cannot open the target; code stays verbatim.
pub fn degrade_unrenderable_links(markdown: &str) -> String {
    if !markdown.contains("](") {
        return markdown.to_string();
    }
    let x = t(markdown);
    s(&map_outside_code(
        &x,
        &mut |prose| {
            let links = md_links(prose);
            let mut out = T::new();
            let mut pos = 0;
            for link in links {
                out.extend_from_slice(&prose[pos..link.start]);
                out.extend_from_slice(&degrade_link(&link, prose));
                pos = link.end;
            }
            out.extend_from_slice(&prose[pos..]);
            out
        },
        true,
    ))
}

fn bare_url_spans(x: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < x.len() {
        if x[i].is_ascii_alphabetic() && (i == 0 || !is_word(x[i - 1])) {
            let start = i;
            while i < x.len() && (is_word(x[i]) || matches!(x[i], '+' | '.' | '-')) {
                i += 1;
            }
            if eq_at(x, i, "://") {
                let mut j = i + 3;
                while j < x.len() && !is_ws(x[j]) && x[j] != '<' && x[j] != '>' && x[j] != '\u{0}' {
                    j += 1;
                }
                if j > i + 3 {
                    out.push((start, j));
                    i = j;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn url_end(url: &[char]) -> usize {
    let mut end = url.len();
    let mut unclosed = url.iter().filter(|c| **c == ')').count() as isize
        - url.iter().filter(|c| **c == '(').count() as isize;
    while end > 0 {
        let ch = url[end - 1];
        if ch == ')' && unclosed > 0 {
            unclosed -= 1;
        } else if !matches!(ch, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"') {
            break;
        }
        end -= 1;
    }
    end
}

fn prose_follows(url: &[char], end: usize) -> bool {
    match url.get(end) {
        None => true,
        Some(c) => {
            matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | ')' | ']' | '}'
            ) || !c.is_ascii()
        }
    }
}

#[derive(Clone)]
enum Mark {
    Str(String),
    Star(usize),
}

struct Fallback {
    enabled: bool,
    start: usize,
    end: usize,
}

struct Opener {
    mark: Mark,
    alive: bool,
    close: Option<Rc<RefCell<Fallback>>>,
    spent: bool,
}

/// One rule decides where a bare URL ends: a mark run inside a URL is URL text
/// unless it closes emphasis opened in prose before the URL.
struct UrlScan {
    text: T,
    stack: Vec<usize>,
    by_mark: HashMap<String, Vec<usize>>,
    openers: Vec<Opener>,
    stars: StarPairing,
    star_openers: HashMap<usize, usize>,
    ends: HashMap<usize, usize>,
}

impl UrlScan {
    fn new(text: &[char]) -> Self {
        Self {
            text: text.to_vec(),
            stack: Vec::new(),
            by_mark: HashMap::new(),
            openers: Vec::new(),
            stars: StarPairing::new(Vec::new(), text),
            star_openers: HashMap::new(),
            ends: HashMap::new(),
        }
    }

    fn run(&mut self, urls: &[(usize, usize)]) -> HashMap<usize, usize> {
        let mut pos = 0;
        for &(a, b) in urls {
            self.prose(pos, a);
            self.url((a, b));
            pos = b;
        }
        self.prose(pos, self.text.len());
        let stack = self.stack.clone();
        self.release(stack, true);
        self.ends.clone()
    }

    fn opener_token(&self, idx: usize) -> Option<usize> {
        match &self.openers[idx].mark {
            Mark::Star(n) => Some(*n),
            Mark::Str(_) => None,
        }
    }

    fn prose(&mut self, start: usize, end: usize) {
        let mut k = start;
        while k < end {
            let c = self.text[k];
            if c == '\n' {
                let run_start = k;
                while k < end && self.text[k] == '\n' {
                    k += 1;
                }
                if k - run_start > 1 {
                    let stack = self.stack.clone();
                    self.release(stack, true);
                } else {
                    let openers = self.single_line_openers();
                    self.release(openers, false);
                }
                continue;
            }
            if c == '*' {
                let run_start = k;
                while k < end && self.text[k] == '*' {
                    k += 1;
                }
                self.star_run(run_start, k);
                continue;
            }
            if (c == '~' && self.text.get(k + 1) == Some(&'~'))
                || (c == '|' && self.text.get(k + 1) == Some(&'|'))
            {
                if k == 0 || self.text[k - 1] != '\\' {
                    let mark = if c == '~' { "~~" } else { "||" };
                    self.delimiter(mark);
                }
                k += 2;
                continue;
            }
            k += 1;
        }
    }

    fn single_line_openers(&mut self) -> Vec<usize> {
        let mut out = Vec::new();
        for name in ["~~", "||"] {
            if let Some(v) = self.by_mark.remove(name) {
                out.extend(v);
            }
        }
        if let Some(v) = self.by_mark.remove("*") {
            for idx in v {
                if let Some(n) = self.opener_token(idx) {
                    if self.stars.delim(n).remaining != 2 {
                        out.push(idx);
                    }
                }
            }
        }
        out
    }

    fn release(&mut self, openers: Vec<usize>, is_stack: bool) {
        for idx in openers {
            if idx >= self.openers.len() {
                continue;
            }
            let close = self.openers[idx].close.clone();
            if self.openers[idx].alive {
                if let Some(rc) = close {
                    let f = rc.borrow();
                    if f.enabled {
                        self.ends.entry(f.start).or_insert(f.end);
                    }
                }
            }
            self.openers[idx].alive = false;
        }
        if is_stack {
            self.stack.clear();
            self.by_mark.clear();
        }
    }

    fn unwind(&mut self, target: usize) {
        while let Some(&top) = self.stack.last() {
            if top == target {
                return;
            }
            self.stack.pop();
            self.release(vec![top], false);
        }
    }

    fn file_star(&mut self, opener: usize) {
        let Some(n) = self.opener_token(opener) else {
            return;
        };
        let bucket = if self.stars.delim(n).remaining == 2 {
            "**"
        } else {
            "*"
        };
        self.by_mark
            .entry(bucket.to_string())
            .or_default()
            .push(opener);
    }

    fn star_run(&mut self, start: usize, end: usize) {
        let Some(tok) = star_token(&self.text, start, end) else {
            return;
        };
        let idx = self.stars.tokens.len();
        self.stars.tokens.push(Tok::Delim(tok));
        let pairs = self.stars.feed(idx);
        for (_, at) in pairs {
            let Some(opener) = self.star_openers.get(&at).copied() else {
                continue;
            };
            if !self.openers[opener].alive {
                continue;
            }
            self.unwind(opener);
            let remaining = self.stars.delim(at).remaining;
            let close = self.openers[opener].close.clone();
            let spent = self.openers[opener].spent;
            if let Some(rc) = close {
                if remaining == 0 || !spent {
                    rc.borrow_mut().enabled = false;
                }
            }
            if remaining == 0 {
                self.openers[opener].alive = false;
                self.stack.pop();
            } else {
                self.file_star(opener);
            }
        }
        let (remaining, can_open) = match &self.stars.tokens[idx] {
            Tok::Delim(d) => (d.remaining, d.can_open),
            Tok::Text(_) => (0, false),
        };
        if remaining > 0 && can_open {
            let opener = self.openers.len();
            self.openers.push(Opener {
                mark: Mark::Star(idx),
                alive: true,
                close: None,
                spent: false,
            });
            self.star_openers.insert(idx, opener);
            self.stack.push(opener);
            self.file_star(opener);
        }
    }

    fn delimiter(&mut self, mark: &str) {
        let mut same = self.by_mark.get(mark).cloned().unwrap_or_default();
        while let Some(&last) = same.last() {
            if self.openers[last].alive {
                break;
            }
            same.pop();
        }
        if let Some(target) = same.pop() {
            self.by_mark.insert(mark.to_string(), same);
            self.unwind(target);
            self.stack.pop();
            self.openers[target].alive = false;
            if let Some(rc) = self.openers[target].close.clone() {
                rc.borrow_mut().enabled = false;
            }
        } else {
            self.by_mark.insert(mark.to_string(), same);
            let opener = self.openers.len();
            self.openers.push(Opener {
                mark: Mark::Str(mark.to_string()),
                alive: true,
                close: None,
                spent: false,
            });
            self.stack.push(opener);
            self.by_mark
                .entry(mark.to_string())
                .or_default()
                .push(opener);
        }
    }

    fn url(&mut self, (a, b): (usize, usize)) {
        let url = self.text[a..b].to_vec();
        let mut k = 0;
        while k < url.len() {
            if !matches!(url[k], '*' | '~' | '|') {
                k += 1;
                continue;
            }
            let run_start = k;
            while k < url.len() && matches!(url[k], '*' | '~' | '|') {
                k += 1;
            }
            if !prose_follows(&url, k) {
                continue;
            }
            let start = run_start + usize::from(escaped_at(&url, run_start));
            if start == k {
                continue;
            }
            let openers = self.innermost(a + start, &url[start..k]);
            if !openers.is_empty() {
                let end = a + url_end(&url[..start]);
                let fallback = Rc::new(RefCell::new(Fallback {
                    enabled: true,
                    start: a,
                    end,
                }));
                for opener in openers {
                    self.openers[opener].close = Some(fallback.clone());
                }
                return;
            }
        }
    }

    fn star_closes(
        &mut self,
        start: usize,
        end: usize,
        journal: &mut Vec<Undo>,
    ) -> (Vec<usize>, bool) {
        let Some(mut tok) = star_token(&self.text, start, end) else {
            return (Vec::new(), false);
        };
        let pairs = self.stars.probe(&mut tok, journal);
        let mut out = Vec::new();
        for (_, at) in pairs {
            if let Some(&opener) = self.star_openers.get(&at) {
                if !out.contains(&opener) {
                    out.push(opener);
                }
            }
        }
        (out, tok.remaining > 0)
    }

    fn innermost(&mut self, at: usize, run: &[char]) -> Vec<usize> {
        while self
            .stack
            .last()
            .is_some_and(|&top| !self.openers[top].alive)
        {
            self.stack.pop();
        }
        let from = self.stack.len().saturating_sub(8);
        let live: Vec<usize> = self.stack[from..]
            .iter()
            .copied()
            .filter(|&i| self.openers[i].alive)
            .collect();
        let mut taken = Vec::new();
        let mut journal = Vec::new();
        let mut pos = 0;
        let mut reach = 0;
        let mut ok = true;
        while pos < run.len() {
            let closed: Vec<usize>;
            if run[pos] == '*' {
                let stars = run[pos..].iter().take_while(|c| **c == '*').count();
                let (close, spare) = self.star_closes(at + pos, at + pos + stars, &mut journal);
                pos += stars;
                if spare && pos < run.len() {
                    ok = false;
                    break;
                }
                closed = close;
            } else {
                let nxt = live.get(reach).copied();
                let matches: Vec<usize> = nxt
                    .into_iter()
                    .filter(|&o| match &self.openers[o].mark {
                        Mark::Str(m) => {
                            let mm = t(m);
                            run[pos..].starts_with(&mm[..])
                        }
                        Mark::Star(_) => false,
                    })
                    .collect();
                closed = matches;
                pos += 2;
            }
            let no_reuse = closed
                .iter()
                .any(|&o| self.openers[o].close.is_some() || !live[reach..].contains(&o));
            if closed.is_empty() || no_reuse {
                ok = false;
                break;
            }
            if pos < run.len()
                && closed.iter().any(|&o| {
                    self.opener_token(o)
                        .is_some_and(|n| self.stars.delim(n).remaining > 0)
                })
            {
                ok = false; // a partly closed run must be last
                break;
            }
            reach = closed
                .iter()
                .filter_map(|&o| live.iter().position(|&l| l == o))
                .max()
                .map_or(reach, |p| p + 1);
            taken.extend(closed);
        }
        if ok {
            for &opener in &taken {
                let spent = match &self.openers[opener].mark {
                    Mark::Str(_) => true,
                    Mark::Star(n) => self.stars.delim(*n).remaining == 0,
                };
                self.openers[opener].spent = spent;
            }
        }
        self.stars.rollback(&mut journal);
        if ok {
            taken
        } else {
            Vec::new()
        }
    }
}

fn stash_bare_urls(x: &[char], stash: &mut Stash) -> T {
    let urls = bare_url_spans(x);
    if urls.is_empty() {
        return x.to_vec();
    }
    let ends = UrlScan::new(x).run(&urls);
    let mut out = T::new();
    let mut pos = 0;
    for (start, end) in urls {
        let stop = ends
            .get(&start)
            .copied()
            .unwrap_or_else(|| start + url_end(&x[start..end]));
        out.extend_from_slice(&x[pos..start]);
        out.extend_from_slice(&stash.put(escape_md(&x[start..stop])));
        pos = stop;
    }
    out.extend_from_slice(&x[pos..]);
    out
}

// ── to_markdown_v2 pipeline ──

/// Closing fence line (`^[ \t]*```[ \t]*\r?$`): returns fence start and match end.
fn closing_fence(x: &[char], start: usize, end: usize) -> Option<(usize, usize)> {
    let mut i = start;
    while i < end && (x[i] == ' ' || x[i] == '\t') {
        i += 1;
    }
    let fence = i;
    if !eq_at(x, i, "```") || x.get(i + 3) == Some(&'`') {
        return None;
    }
    i += 3;
    while i < end && (x[i] == ' ' || x[i] == '\t') {
        i += 1;
    }
    if i < end && x[i] == '\r' {
        i += 1;
    }
    (i == end).then_some((fence, i))
}

fn protect_fenced(x: &[char], stash: &mut Stash) -> T {
    let mut out = T::new();
    let mut emit = 0;
    let mut scan = 0;
    while scan < x.len() {
        let line_start = if scan == 0 {
            0
        } else {
            rfind_char(x, '\n', 0, scan).map_or(0, |p| p + 1)
        };
        let line_end = find_char(x, '\n', line_start, x.len()).unwrap_or(x.len());
        if line_start > emit {
            out.extend_from_slice(&x[emit..line_start]);
            emit = line_start;
        }
        let mut matched = None;
        if let Some(fstart) = find_pat(x, "```", line_start, line_end) {
            if x.get(fstart + 3) != Some(&'`') {
                let mut e = fstart + 3;
                while e < line_end && x[e] != '`' && x[e] != '\n' {
                    e += 1;
                }
                if e <= line_end && x.get(e) == Some(&'\n') {
                    let mut j = e + 1;
                    while j < x.len() {
                        let le = find_char(x, '\n', j, x.len()).unwrap_or(x.len());
                        if let Some((_fence, close_end)) = closing_fence(x, j, le) {
                            matched = Some((fstart, e, j, close_end));
                            break;
                        }
                        if le == x.len() {
                            break;
                        }
                        j = le + 1;
                    }
                }
            }
        }
        if let Some((fstart, opening_end, close_line_start, close_end)) = matched {
            out.extend_from_slice(&x[line_start..fstart]); // lead-in prose stays prose
            let mut value = T::new();
            value.extend_from_slice(&x[fstart..=opening_end]); // opening fence and newline
            for &c in &x[opening_end + 1..close_line_start] {
                if c == '\\' || c == '`' {
                    value.push('\\');
                }
                value.push(c);
            }
            value.extend_from_slice(&x[close_line_start..close_end]); // closing fence with its indent
            out.extend_from_slice(&stash.put(value));
            emit = if x.get(close_end) == Some(&'\n') {
                close_end + 1
            } else {
                close_end
            };
            scan = emit;
        } else {
            scan = if line_end < x.len() {
                line_end + 1
            } else {
                x.len()
            };
        }
    }
    out.extend_from_slice(&x[emit..]);
    out
}

fn stash_inline_code(x: &[char], stash: &mut Stash) -> T {
    let mut runs = Vec::new();
    let mut i = 0;
    while i < x.len() {
        if x[i] == '`' {
            let start = i;
            while i < x.len() && x[i] == '`' {
                i += 1;
            }
            runs.push((start, i));
        } else {
            i += 1;
        }
    }
    if runs.is_empty() {
        return x.to_vec();
    }
    let mut breaks: Vec<usize> = x
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == '\r' || **c == '\n')
        .map(|(i, _)| i)
        .collect();
    breaks.push(x.len());
    let mut next_same: Vec<Option<usize>> = vec![None; runs.len()];
    let mut last: HashMap<usize, usize> = HashMap::new();
    for k in (0..runs.len()).rev() {
        let width = runs[k].1 - runs[k].0;
        next_same[k] = last.get(&width).copied();
        last.insert(width, k);
    }
    let mut literal = HashSet::new();
    let mut out = T::new();
    let mut pos = 0;
    let mut k = 0;
    while k < runs.len() {
        let (opener, b) = runs[k];
        let width = b - opener;
        let mut close = next_same[k];
        if let Some(c) = close {
            if runs[c].0 > breaks[bisect_left(&breaks, b)] {
                close = None; // a code span never crosses a line
            }
        }
        if literal.contains(&k) || close.is_none() {
            k += 1;
            continue;
        }
        let c = close.unwrap();
        let content = &x[b..runs[c].0];
        if width > 2 || (width == 2 && content.contains(&'`')) {
            literal.insert(c);
            k += 1;
            continue;
        }
        out.extend_from_slice(&x[pos..opener]);
        let mut value = vec!['`'];
        for &ch in content {
            if ch == '\\' || ch == '`' {
                value.push('\\');
            }
            value.push(ch);
        }
        value.push('`');
        out.extend_from_slice(&stash.put(value));
        pos = runs[c].1;
        k = c + 1;
    }
    out.extend_from_slice(&x[pos..]);
    out
}

fn convert_links(x: &[char], stash: &mut Stash) -> T {
    let mut out = T::new();
    let mut pos = 0;
    for link in md_links(x) {
        out.extend_from_slice(&x[pos..link.start]);
        let label = &x[link.label.0..link.label.1];
        let target = &x[link.target.0..link.target.1];
        if crosses_quote_edge(x, link.start, link.end) {
            out.extend_from_slice(&x[link.start..link.end]);
        } else if !link_target_renders(&s(target)) {
            out.extend_from_slice(&stash.put(escape_md(label)));
        } else {
            let mut value = vec!['['];
            value.extend_from_slice(&escape_md(label));
            value.extend_from_slice(&t("]("));
            for &c in target {
                if c == '\\' || c == ')' {
                    value.push('\\');
                }
                value.push(c);
            }
            value.push(')');
            out.extend_from_slice(&stash.put(value));
        }
        pos = link.end;
    }
    out.extend_from_slice(&x[pos..]);
    out
}

fn strip_header_bold(x: &[char]) -> T {
    let mut out = T::new();
    let mut i = 0;
    while i < x.len() {
        if eq_at(x, i, "**") {
            if let Some(end) = find_pat(x, "**", i + 2, x.len()) {
                if end > i + 2 {
                    out.extend_from_slice(&x[i + 2..end]);
                    i = end + 2;
                    continue;
                }
            }
        }
        out.push(x[i]);
        i += 1;
    }
    out
}

fn convert_headers(x: &[char], stash: &mut Stash) -> T {
    let mut out = T::new();
    let mut line_start = 0;
    while line_start <= x.len() {
        let line_end = find_char(x, '\n', line_start, x.len()).unwrap_or(x.len());
        let line = &x[line_start..line_end];
        let mut hashes = 0;
        while hashes < line.len() && line[hashes] == '#' {
            hashes += 1;
        }
        let mut i = hashes;
        while i < line.len() && is_ws(line[i]) {
            i += 1;
        }
        if (1..=6).contains(&hashes) && i > hashes && i < line.len() {
            let inner = strip_header_bold(trim(&line[i..]));
            let mut value = vec!['*'];
            value.extend_from_slice(&escape_md(&inner));
            value.push('*');
            out.extend_from_slice(&stash.put(value));
        } else {
            out.extend_from_slice(line);
        }
        if line_end == x.len() {
            break;
        }
        out.push('\n');
        line_start = line_end + 1;
    }
    out
}

fn hide_expandable_quote(x: &[char]) -> T {
    let mut out = T::new();
    let mut line_start = 0;
    while line_start <= x.len() {
        let line_end = find_char(x, '\n', line_start, x.len()).unwrap_or(x.len());
        let line = &x[line_start..line_end];
        let mut replace = false;
        if eq_at(line, 0, "**") {
            let mut i = 2;
            let mut n = 0;
            while i < line.len() && line[i] == '>' && n < 3 {
                i += 1;
                n += 1;
            }
            replace = n > 0 && line.get(i) == Some(&' ') && n <= 3;
        }
        if replace {
            out.extend_from_slice(&t(EQ));
            out.extend_from_slice(&line[2..]);
        } else {
            out.extend_from_slice(line);
        }
        if line_end == x.len() {
            break;
        }
        out.push('\n');
        line_start = line_end + 1;
    }
    out
}

fn wrap_delims(x: &[char], open: &str, delim: &str, close: &str, stash: &mut Stash) -> T {
    let o = t(open);
    let d_len = delim.chars().count();
    let c = t(close);
    let mut out = T::new();
    let mut pos = 0;
    let mut i = 0;
    while i < x.len() {
        if x[i..].starts_with(&o[..]) {
            let line_end = find_char(x, '\n', i, x.len()).unwrap_or(x.len());
            if let Some(end) = find_pat(x, delim, i + o.len(), line_end) {
                if end > i + o.len() {
                    out.extend_from_slice(&x[pos..i]);
                    let mut value = c.clone();
                    value.extend_from_slice(&escape_md(&x[i + o.len()..end]));
                    value.extend_from_slice(&c);
                    out.extend_from_slice(&stash.put(value));
                    pos = end + d_len;
                    i = pos;
                    continue;
                }
            }
        }
        i += 1;
    }
    out.extend_from_slice(&x[pos..]);
    out
}

fn quote_prefix(line: &[char], expandable_ok: bool) -> Option<usize> {
    let mut i = 0;
    if expandable_ok && eq_at(line, 0, EQ) {
        i = EQ.chars().count();
    }
    let mut n = 0;
    while i < line.len() && line[i] == '>' && n < 3 {
        i += 1;
        n += 1;
    }
    if n == 0 || line.get(i) != Some(&' ') || i + 1 >= line.len() {
        return None;
    }
    Some(i + 1)
}

fn convert_blockquote_block(lines: &[T], stash: &mut Stash) -> T {
    let expandable = quote_prefix(&lines[0], true).is_some_and(|_| eq_at(&lines[0], 0, EQ));
    let mut out = T::new();
    for (index, line) in lines.iter().enumerate() {
        let at = quote_prefix(line, index == 0).unwrap_or(0);
        let mut prefix = line[..at.saturating_sub(1)].to_vec();
        if index == 0 {
            let eq = t(EQ);
            if prefix.starts_with(&eq[..]) {
                let mut rest = t("**");
                rest.extend_from_slice(&prefix[eq.len()..]);
                prefix = rest;
            }
        }
        let mut content = line[at..].to_vec();
        let last = expandable && index + 1 == lines.len() && content.ends_with(&t("||"));
        if last {
            content.truncate(content.len() - 2);
        }
        let mut value = prefix;
        value.push(' ');
        value.extend_from_slice(&escape_md(&content));
        if last {
            value.extend_from_slice(&t("||"));
        }
        if index > 0 {
            out.push('\n');
        }
        out.extend_from_slice(&stash.put(value));
    }
    out
}

fn convert_blockquotes(x: &[char], stash: &mut Stash) -> T {
    let string = s(x);
    let lines: Vec<T> = string.split('\n').map(t).collect();
    let mut out = T::new();
    let mut i = 0;
    while i < lines.len() {
        if quote_prefix(&lines[i], true).is_some() {
            let mut block = vec![lines[i].clone()];
            let mut j = i + 1;
            while j < lines.len() && quote_prefix(&lines[j], false).is_some() {
                block.push(lines[j].clone());
                j += 1;
            }
            out.extend_from_slice(&convert_blockquote_block(&block, stash));
            i = j;
        } else {
            out.extend_from_slice(&lines[i]);
            i += 1;
        }
        if i < lines.len() {
            out.push('\n');
        }
    }
    out
}

fn escape_bare_segment(seg: &[char]) -> T {
    let mut out = T::new();
    for (i, &c) in seg.iter().enumerate() {
        let mut keep = i > 0 && seg[i - 1] == '\\';
        if c == '(' && i > 0 && seg[i - 1] == ']' {
            keep = true;
        }
        if c == ')' {
            let before = &seg[..i];
            let before_str = s(before);
            if before_str.contains("](http") || before_str.contains("](") {
                let mut depth: isize = 0;
                let low = i.saturating_sub(2000);
                for j in (low..i).rev() {
                    if seg[j] == '(' {
                        depth -= 1;
                        if depth < 0 {
                            if j > 0 && seg[j - 1] == ']' {
                                keep = true;
                            }
                            break;
                        }
                    } else if seg[j] == ')' {
                        depth += 1;
                    }
                }
            }
        }
        if !keep && matches!(c, '(' | ')' | '{' | '}') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn safety_brackets(x: &[char]) -> T {
    let mut out = T::new();
    let mut pos = 0;
    let mut i = 0;
    while i < x.len() {
        if eq_at(x, i, "```") {
            if let Some(e) = find_pat(x, "```", i + 3, x.len()) {
                out.extend_from_slice(&escape_bare_segment(&x[pos..i]));
                out.extend_from_slice(&x[i..e + 3]);
                pos = e + 3;
                i = pos;
                continue;
            }
        }
        if x[i] == '`' {
            if let Some(e) = find_char(x, '`', i + 1, x.len()) {
                if !x[i + 1..e].iter().any(|c| *c == '\r' || *c == '\n') {
                    out.extend_from_slice(&escape_bare_segment(&x[pos..i]));
                    out.extend_from_slice(&x[i..e + 1]);
                    pos = e + 1;
                    i = pos;
                    continue;
                }
            }
        }
        i += 1;
    }
    out.extend_from_slice(&escape_bare_segment(&x[pos..]));
    out
}

/// Convert standard markdown to Telegram MarkdownV2. Code is stashed behind
/// placeholders first, constructs become MarkdownV2 syntax, everything else
/// is escaped.
pub fn to_markdown_v2(content: &str) -> String {
    if content.is_empty() {
        return content.to_string();
    }
    let mut x = t(content);
    let mut stash = Stash::default();
    if x.contains(&'\\') {
        x = map_outside_code(&x, &mut normalize_latex_macros, true);
    }
    x = wrap_markdown_tables(&x);
    x = protect_fenced(&x, &mut stash);
    x = stash_inline_code(&x, &mut stash);
    x = convert_links(&x, &mut stash);
    x = stash_bare_urls(&x, &mut stash);
    x = convert_headers(&x, &mut stash);
    x = hide_expandable_quote(&x);
    x = resolve_emphasis(&x, &mut stash, &|prose| escape_md(prose));
    x = wrap_delims(&x, "~~", "~~", "~", &mut stash);
    x = wrap_delims(&x, "||", "||", "||", &mut stash);
    x = convert_blockquotes(&x, &mut stash);
    let eq = t(EQ);
    if let Some(mut at) = find_pat(&x, EQ, 0, x.len()) {
        while at < x.len() {
            x.splice(at..at + eq.len(), t("**"));
            at = match find_pat(&x, EQ, at + 2, x.len()) {
                Some(next) => next,
                None => break,
            };
        }
    }
    x = escape_md(&x);
    x = stash.expand(&x);
    s(&safety_brackets(&x))
}

// Span-edge queries exposed for parity with the upstream `_SpanEdges`.
/// Whether a newline lies inside `text[start..end]`.
pub fn span_has_newline(text: &str, start: usize, end: usize) -> bool {
    SpanEdges::new(&t(text)).has_newline(start, end)
}
/// Whether a blank line lies fully inside `text[start..end]`.
pub fn span_has_blank_line(text: &str, start: usize, end: usize) -> bool {
    SpanEdges::new(&t(text)).has_blank_line(start, end)
}
/// Whether a newline bordering a quote line lies inside `text[start..end]`.
pub fn span_crosses_quote_edge(text: &str, start: usize, end: usize) -> bool {
    SpanEdges::new(&t(text)).crosses_quote_edge(start, end)
}
/// Whether a link/emphasis span would be cut by a Telegram blockquote edge.
pub fn crosses_quote(text: &str, start: usize, end: usize) -> bool {
    crosses_quote_edge(&t(text), start, end)
}
