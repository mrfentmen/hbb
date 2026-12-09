//! Fuzzy find-and-replace for LLM-generated edits.
//!
//! PARITY: tools/fuzzy_match.py @ a6d60ed (856 LOC, ported 1:1 for observable
//! behavior). An ordered chain of increasingly permissive strategies lets
//! whitespace, indentation, escaping, and Unicode drift in tool-call arguments
//! still land on the intended region:
//!
//! ```text
//! new_content, match_count, strategy, error = fuzzy_find_and_replace(
//!     content, old_string, new_string, replace_all=False)
//! ```
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - `_note_edit_match` is a no-op: the `hermes_cli` observability meter it
//!   reports to has no Rust seam yet. Match outcomes are unchanged.
//! - `str.strip()`/`lstrip()` map to `trim`/`trim_start` (Unicode
//!   `White_Space`). Python additionally strips `\x1c`-`\x1f` and matches
//!   them with `\s`; Rust does not. Unreachable for realistic tool-call text.
//! - Gutter line numbers parse as `u64` (Python ints are unbounded); an
//!   absurd number declines the gutter instead of matching.
//! - `find_closest_lines` splits lines on `\r\n` / `\r` / `\n` (Python
//!   `splitlines` also splits exotic boundaries like `\x0b`, `\x85`,
//!   `\u2028`).
//! - `SequenceMatcher` is a faithful port of CPython `difflib` (including
//!   the `autojunk` rule); upstream call sites pass `isjunk=None`.
//! - The `escape_drift_autocorrect` pre-step (`maybe_correct_escape_drift`)
//!   is embedded here as private helpers (same file, same behavior) so this
//!   module matches upstream without crossing into another lane's file.

use std::collections::{HashMap, HashSet};

use once_cell::sync::Lazy;
use regex::Regex;

/// Character span `(start, end)` in `content` (char indices, end exclusive).
/// Mirrors upstream `Span = tuple[int, int]` (Python `str` indices count
/// Unicode code points, and so do these).
pub type Span = (usize, usize);

/// Error when `old_string` and `new_string` are identical.
pub const IDENTICAL_STRINGS_ERROR: &str = "No edit was applied because old_string and new_string are identical. Provide the existing text to replace in old_string and the changed replacement text in new_string.";

/// Note appended when a read_file `N|` gutter was stripped before matching.
pub const GUTTER_STRIPPED_NOTE: &str = "old_string carried read_file's line-number prefixes (`N|`); they were stripped before matching. Send file text without the `N|` gutter next time.";

/// Error when `new_string`'s `N|` prefixes are not a clean read_file gutter.
pub const GUTTER_NEW_STRING_ERROR: &str = "old_string looks like read_file output with its `N|` line-number prefixes, but new_string's `N|` prefixes are not a clean read_file gutter (missing on some non-blank lines, or not numbered consecutively), so the intended replacement text is ambiguous. Resend both strings without any `N|` prefixes.";

/// Suffix for a no-match error when a gutter was stripped first.
pub const GUTTER_MISS_SUFFIX: &str = " (its read_file `N|` line-number prefixes were stripped first; only an exact or whitespace-tolerant match of the remaining text is accepted)";

/// Ordered chain: precise strategies first, similarity-based last.
/// Mirrors upstream `STRATEGIES`.
pub static STRATEGIES: &[(&str, fn(&str, &str) -> Vec<Span>)] = &[
    ("exact", strategy_exact),
    ("line_trimmed", strategy_line_trimmed),
    ("whitespace_normalized", strategy_whitespace_normalized),
    ("indentation_flexible", strategy_indentation_flexible),
    ("escape_normalized", strategy_escape_normalized),
    ("trimmed_boundary", strategy_trimmed_boundary),
    ("unicode_normalized", strategy_unicode_normalized),
    ("whitespace_collapsed", strategy_whitespace_collapsed),
    ("block_anchor", strategy_block_anchor),
    ("context_aware", strategy_context_aware),
];

/// Matches from these only *approximately* resemble `old_string`.
/// Mirrors upstream `SIMILARITY_STRATEGIES`.
pub static SIMILARITY_STRATEGIES: &[&str] = &["block_anchor", "context_aware"];

static GUTTER_LINE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^(\d+)\|").expect("fuzzy_match gutter re"));
static WS_TAB_RUN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[ \t]+").expect("fuzzy_match ws-tab re"));
static WS_RUN: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").expect("fuzzy_match ws re"));
static WS_RUN2: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\s{2,}").expect("fuzzy_match ws-run re"));

/// Map a typographic Unicode character to its ASCII replacement.
fn unicode_replacement(ch: char) -> Option<&'static str> {
    match ch {
        '\u{201c}' | '\u{201d}' => Some("\""),
        '\u{2018}' | '\u{2019}' => Some("'"),
        '\u{2014}' => Some("--"),
        '\u{2013}' | '\u{2212}' => Some("-"),
        '\u{2026}' => Some("..."),
        '\u{00a0}'
        | '\u{2000}'
        | '\u{2001}'
        | '\u{2002}'
        | '\u{2003}'
        | '\u{2004}'
        | '\u{2005}'
        | '\u{2006}'
        | '\u{2007}'
        | '\u{2008}'
        | '\u{2009}'
        | '\u{200a}'
        | '\u{202f}'
        | '\u{205f}'
        | '\u{3000}' => Some(" "),
        _ => None,
    }
}

/// Map typographic Unicode variants to ASCII equivalents.
pub fn unicode_normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match unicode_replacement(ch) {
            Some(repl) => out.push_str(repl),
            None => out.push(ch),
        }
    }
    out
}

// ── Position helpers ─────────────────────────────────────────────────────

/// Character span covering `content_lines[start_line:end_line]` (end exclusive).
fn calculate_line_positions(
    content_lines: &[&str],
    start_line: usize,
    end_line: usize,
    content_length: usize,
) -> Span {
    let start_pos: usize = content_lines[..start_line]
        .iter()
        .map(|l| l.chars().count() + 1)
        .sum();
    let end_pos: usize = content_lines[..end_line]
        .iter()
        .map(|l| l.chars().count() + 1)
        .sum::<usize>()
        .saturating_sub(1);
    (start_pos, content_length.min(end_pos))
}

/// Spans of every `n`-line window starting at `i` for which `accept(i)`.
fn window_spans(
    content: &str,
    content_lines: &[&str],
    n: usize,
    accept: &dyn Fn(usize) -> bool,
) -> Vec<Span> {
    let mut out = Vec::new();
    if n == 0 || n > content_lines.len() {
        return out;
    }
    let len = content.chars().count();
    for i in 0..=(content_lines.len() - n) {
        if accept(i) {
            out.push(calculate_line_positions(content_lines, i, i + n, len));
        }
    }
    out
}

/// Match `pattern` against `content` after applying `transform` to each line block.
fn match_transformed_lines<F>(content: &str, pattern: &str, transform: F) -> Vec<Span>
where
    F: Fn(&[&str]) -> Vec<String>,
{
    let content_lines: Vec<&str> = content.split('\n').collect();
    let pattern_lines: Vec<&str> = pattern.split('\n').collect();
    let pattern_norm = transform(&pattern_lines);
    let n = pattern_norm.len();
    window_spans(content, &content_lines, n, &|i| {
        transform(&content_lines[i..i + n]) == pattern_norm
    })
}

/// Strip whitespace on the first and last lines only.
fn strip_boundary(lines: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
    if let Some(first) = v.first_mut() {
        *first = first.trim().to_string();
    }
    if v.len() > 1 {
        if let Some(last) = v.last_mut() {
            *last = last.trim().to_string();
        }
    }
    v
}

/// Map each original index to its index in `unicode_normalize(original)`
/// (replacements can expand one char into several). Length `len+1`; the
/// last entry is a sentinel one past the final character.
fn build_orig_to_norm_map(original: &str) -> Vec<usize> {
    let mut result = Vec::with_capacity(original.chars().count() + 1);
    let mut norm_pos = 0usize;
    for ch in original.chars() {
        result.push(norm_pos);
        norm_pos += unicode_replacement(ch).map_or(1, |r| r.chars().count());
    }
    result.push(norm_pos);
    result
}

/// `norm_pos` -> first original position mapping to it.
fn invert_norm_map(orig_to_norm: &[usize]) -> HashMap<usize, usize> {
    let mut inverted = HashMap::new();
    for (orig_pos, &norm_pos) in orig_to_norm[..orig_to_norm.len() - 1].iter().enumerate() {
        inverted.entry(norm_pos).or_insert(orig_pos);
    }
    inverted
}

/// Walk from `orig_start` until the mapped position reaches `norm_end`.
fn norm_end_to_orig(orig_to_norm: &[usize], orig_start: usize, norm_end: usize) -> usize {
    let orig_len = orig_to_norm.len() - 1;
    let mut orig_end = orig_start;
    while orig_end < orig_len && orig_to_norm[orig_end] < norm_end {
        orig_end += 1;
    }
    orig_end
}

/// Convert spans in the normalised string to original-string spans.
fn map_positions_norm_to_orig(orig_to_norm: &[usize], norm_matches: &[Span]) -> Vec<Span> {
    let norm_to_orig_start = invert_norm_map(orig_to_norm);
    let mut results = Vec::new();
    for &(norm_start, norm_end) in norm_matches {
        if let Some(&orig_start) = norm_to_orig_start.get(&norm_start) {
            results.push((orig_start, norm_end_to_orig(orig_to_norm, orig_start, norm_end)));
        }
    }
    results
}

/// Best-effort span mapping for `[ \t]+` -> `' '` whitespace collapsing.
fn map_normalized_positions(
    original: &str,
    normalized: &str,
    normalized_matches: &[Span],
) -> Vec<Span> {
    let orig: Vec<char> = original.chars().collect();
    let norm: Vec<char> = normalized.chars().collect();
    let mut orig_to_norm: Vec<usize> = Vec::with_capacity(orig.len());
    let (mut oi, mut ni) = (0usize, 0usize);
    while oi < orig.len() && ni < norm.len() {
        if orig[oi] == norm[ni] {
            orig_to_norm.push(ni);
            oi += 1;
            ni += 1;
        } else if (orig[oi] == ' ' || orig[oi] == '\t') && norm[ni] == ' ' {
            // Collapsed run: advance ni only once the run is consumed.
            orig_to_norm.push(ni);
            oi += 1;
            if oi < orig.len() && orig[oi] != ' ' && orig[oi] != '\t' {
                ni += 1;
            }
        } else {
            // Extra whitespace in original, or a mismatch normalization should
            // never produce — either way, pin to the current ni.
            orig_to_norm.push(ni);
            oi += 1;
        }
    }
    orig_to_norm.extend(std::iter::repeat(norm.len()).take(orig.len() - oi));

    let mut norm_to_orig_start: HashMap<usize, usize> = HashMap::new();
    let mut norm_to_orig_end: HashMap<usize, usize> = HashMap::new();
    for (orig_pos, &norm_pos) in orig_to_norm.iter().enumerate() {
        norm_to_orig_start.entry(norm_pos).or_insert(orig_pos);
        norm_to_orig_end.insert(norm_pos, orig_pos);
    }

    let mut original_matches = Vec::new();
    for &(norm_start, norm_end) in normalized_matches {
        let orig_start = match norm_to_orig_start.get(&norm_start) {
            Some(&s) => s,
            None => orig_to_norm
                .iter()
                .position(|&n| n >= norm_start)
                .unwrap_or(orig.len()),
        };
        let mut orig_end = if norm_end > 0 {
            match norm_to_orig_end.get(&(norm_end - 1)) {
                Some(&e) => e + 1,
                None => orig_start + (norm_end - norm_start),
            }
        } else {
            orig_start + (norm_end - norm_start)
        };
        // Absorb trailing collapsed whitespace only when the normalized match
        // itself ended in a space; otherwise the first whitespace after the
        // match is a word boundary that must survive.
        if norm_end > 0 && norm_end < norm.len() && norm[norm_end - 1] == ' ' {
            while orig_end < orig.len() && (orig[orig_end] == ' ' || orig[orig_end] == '\t') {
                orig_end += 1;
            }
        }
        original_matches.push((orig_start, orig_end.min(orig.len())));
    }
    original_matches
}

/// `bisect.bisect_left` over a sorted slice.
fn bisect_left(a: &[usize], x: usize) -> usize {
    let (mut lo, mut hi) = (0, a.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if a[mid] < x {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// `bisect.bisect_right` over a sorted slice.
fn bisect_right(a: &[usize], x: usize) -> usize {
    let (mut lo, mut hi) = (0, a.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if x < a[mid] {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

/// Map every byte offset of `s` to its char index (mid-char bytes map to
/// their own char; only char boundaries are ever queried).
fn byte_to_char_map(s: &str) -> Vec<usize> {
    let bytes = s.as_bytes();
    let mut map = vec![0usize; bytes.len() + 1];
    let mut ci = 0usize;
    let mut it = s.char_indices().peekable();
    while let Some((b, _)) = it.next() {
        let next_b = it.peek().map(|(nb, _)| *nb).unwrap_or(bytes.len());
        for k in b..next_b {
            map[k] = ci;
        }
        ci += 1;
    }
    map[bytes.len()] = ci;
    map
}

// ── Strategies ───────────────────────────────────────────────────────────
// Each takes `(content, pattern)` and returns `(start, end)` spans in the
// ORIGINAL content.

/// Strategy 1: exact, non-overlapping occurrences (`str.replace` semantics —
/// overlapping spans would corrupt the file under replace_all).
pub fn strategy_exact(content: &str, pattern: &str) -> Vec<Span> {
    if pattern.is_empty() {
        // Mirror `re.finditer(re.escape(""), content)`: an empty match at
        // every char boundary.
        let n = content.chars().count();
        return (0..=n).map(|i| (i, i)).collect();
    }
    let map = byte_to_char_map(content);
    let mut out = Vec::new();
    for (b, _) in content.match_indices(pattern) {
        out.push((map[b], map[b + pattern.len()]));
    }
    out
}

/// Strategy 2: strip each line before comparing.
pub fn strategy_line_trimmed(content: &str, pattern: &str) -> Vec<Span> {
    match_transformed_lines(content, pattern, |ls| {
        ls.iter().map(|l| l.trim().to_string()).collect()
    })
}

/// Strategy 3: collapse runs of spaces/tabs to a single space.
pub fn strategy_whitespace_normalized(content: &str, pattern: &str) -> Vec<Span> {
    let content_normalized = WS_TAB_RUN.replace_all(content, " ").into_owned();
    let pattern_normalized = WS_TAB_RUN.replace_all(pattern, " ").into_owned();
    let matches_in_normalized = strategy_exact(&content_normalized, &pattern_normalized);
    if matches_in_normalized.is_empty() {
        return Vec::new();
    }
    map_normalized_positions(content, &content_normalized, &matches_in_normalized)
}

/// Hard-wrapped text: every whitespace run (line breaks included) equals one
/// space, every other character must match exactly.
pub fn strategy_whitespace_collapsed(content: &str, pattern: &str) -> Vec<Span> {
    if pattern != pattern.trim() {
        return Vec::new();
    }
    let norm_content = WS_RUN.replace_all(content, " ").into_owned();
    let norm_pattern = WS_RUN.replace_all(pattern, " ").into_owned();
    let matches = strategy_exact(&norm_content, &norm_pattern);
    // The common miss stays two cheap passes: no per-character mapping.
    if matches.is_empty() {
        return Vec::new();
    }
    let cmap = byte_to_char_map(content);
    // Normalized index of each multi-char run.
    let mut run_starts: Vec<usize> = Vec::new();
    // Characters collapsed away before run k.
    let mut shrunk: Vec<usize> = vec![0];
    for m in WS_RUN2.find_iter(content) {
        run_starts.push(cmap[m.start()] - shrunk[shrunk.len() - 1]);
        let run_chars = content[m.start()..m.end()].chars().count();
        shrunk.push(shrunk[shrunk.len() - 1] + run_chars - 1);
    }
    // Runs strictly before norm_pos are fully behind it.
    let to_original = |norm_pos: usize| norm_pos + shrunk[bisect_left(&run_starts, norm_pos)];
    matches
        .into_iter()
        .map(|(s, e)| (to_original(s), to_original(e)))
        .collect()
}

/// Strategy 4: ignore leading indentation entirely.
pub fn strategy_indentation_flexible(content: &str, pattern: &str) -> Vec<Span> {
    match_transformed_lines(content, pattern, |ls| {
        ls.iter()
            .map(|l| l.trim_start().to_string())
            .collect()
    })
}

/// Strategy 5: treat literal `\n`/`\t`/`\r` in the pattern as control chars.
pub fn strategy_escape_normalized(content: &str, pattern: &str) -> Vec<Span> {
    let pattern_unescaped = pattern
        .replace("\\n", "\n")
        .replace("\\t", "\t")
        .replace("\\r", "\r");
    if pattern_unescaped == pattern {
        return Vec::new();
    }
    strategy_exact(content, &pattern_unescaped)
}

/// Strategy 6: strip whitespace on the first and last lines only.
pub fn strategy_trimmed_boundary(content: &str, pattern: &str) -> Vec<Span> {
    match_transformed_lines(content, pattern, strip_boundary)
}

/// Strategy 7: exact/line-trimmed match after Unicode->ASCII normalisation.
pub fn strategy_unicode_normalized(content: &str, pattern: &str) -> Vec<Span> {
    let norm_pattern = unicode_normalize(pattern);
    let norm_content = unicode_normalize(content);
    if norm_content == content && norm_pattern == pattern {
        return Vec::new();
    }
    let mut norm_matches = strategy_exact(&norm_content, &norm_pattern);
    if norm_matches.is_empty() {
        norm_matches = strategy_line_trimmed(&norm_content, &norm_pattern);
    }
    if norm_matches.is_empty() {
        return Vec::new();
    }
    map_positions_norm_to_orig(&build_orig_to_norm_map(content), &norm_matches)
}

/// Strategy 8: anchor on first+last lines, similarity-score the middle.
pub fn strategy_block_anchor(content: &str, pattern: &str) -> Vec<Span> {
    let norm_pat = unicode_normalize(pattern);
    let pattern_lines: Vec<&str> = norm_pat.split('\n').collect();
    if pattern_lines.len() < 2 {
        return Vec::new();
    }
    let first_line = pattern_lines[0].trim();
    let last_line = pattern_lines[pattern_lines.len() - 1].trim();
    let n = pattern_lines.len();

    // Match on normalized lines; offsets come from the ORIGINAL lines so
    // multi-char expansions (em-dash -> '--') don't shift positions.
    let norm_content = unicode_normalize(content);
    let norm_content_lines: Vec<&str> = norm_content.split('\n').collect();
    let mut potential_matches = HashSet::new();
    if n <= norm_content_lines.len() {
        for i in 0..=(norm_content_lines.len() - n) {
            if norm_content_lines[i].trim() == first_line
                && norm_content_lines[i + n - 1].trim() == last_line
            {
                potential_matches.insert(i);
            }
        }
    }
    // Looser thresholds (0.10/0.30) matched unrelated blocks; these are the safe floor.
    let threshold = if potential_matches.len() == 1 {
        0.50
    } else {
        0.70
    };
    let pattern_middle = pattern_lines[1..pattern_lines.len() - 1].join("\n");

    let content_lines: Vec<&str> = content.split('\n').collect();
    window_spans(content, &content_lines, n, &|i| {
        if !potential_matches.contains(&i) {
            return false;
        }
        if n <= 2 {
            return true;
        }
        let content_middle = norm_content_lines[i + 1..i + n - 1].join("\n");
        sequence_ratio(&content_middle, &pattern_middle) >= threshold
    })
}

/// Strategy 9 (last resort): anchored per-line similarity, every non-blank
/// line >= 0.80. The anchor pre-filter bounds the scan; the all-lines rule
/// stops coincidental matches.
pub fn strategy_context_aware(content: &str, pattern: &str) -> Vec<Span> {
    let pattern_lines: Vec<&str> = pattern.split('\n').collect();
    let content_lines: Vec<&str> = content.split('\n').collect();
    let n = pattern_lines.len();
    if n > content_lines.len() {
        return Vec::new();
    }
    let first_pat = pattern_lines[0].trim();
    let last_pat = pattern_lines[n - 1].trim();

    window_spans(content, &content_lines, n, &|i| {
        let block = &content_lines[i..i + n];
        if sim(first_pat, block[0].trim()) < 0.80 {
            return false;
        }
        if sim(last_pat, block[n - 1].trim()) < 0.80 {
            return false;
        }
        pattern_lines
            .iter()
            .zip(block.iter())
            .all(|(p, c)| p.trim().is_empty() || sim(p.trim(), c.trim()) >= 0.80)
    })
}

fn sim(a: &str, b: &str) -> f64 {
    if a == b {
        1.0
    } else {
        sequence_ratio(a, b)
    }
}

fn precise_strategies() -> Vec<(&'static str, fn(&str, &str) -> Vec<Span>)> {
    STRATEGIES
        .iter()
        .filter(|(n, _)| !SIMILARITY_STRATEGIES.contains(n))
        .copied()
        .collect()
}

fn similarity_strategies() -> Vec<(&'static str, fn(&str, &str) -> Vec<Span>)> {
    STRATEGIES
        .iter()
        .filter(|(n, _)| SIMILARITY_STRATEGIES.contains(n))
        .copied()
        .collect()
}

fn whole_line_strategies() -> Vec<(&'static str, fn(&str, &str) -> Vec<Span>)> {
    STRATEGIES
        .iter()
        .filter(|(n, _)| *n == "line_trimmed")
        .copied()
        .collect()
}

// ── difflib SequenceMatcher ──────────────────────────────────────────────
// Faithful port of CPython `difflib.SequenceMatcher` for the call sites
// above (`isjunk=None`, `autojunk` rule kept).

struct SequenceMatcher {
    a: Vec<char>,
    b: Vec<char>,
    /// `b` char -> sorted indices in `b` (junk/popular chars removed).
    b2j: HashMap<char, Vec<usize>>,
}

impl SequenceMatcher {
    fn new(a: &str, b: &str) -> Self {
        let bv: Vec<char> = b.chars().collect();
        let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, &ch) in bv.iter().enumerate() {
            b2j.entry(ch).or_default().push(i);
        }
        // autojunk: chars appearing in more than 1% of a long `b` (+1) never
        // seed a match. No-op below len 200.
        let n = bv.len();
        if n >= 200 {
            let ntest = n / 100 + 1;
            let popular: Vec<char> = b2j
                .iter()
                .filter(|(_, idxs)| idxs.len() > ntest)
                .map(|(&k, _)| k)
                .collect();
            for k in popular {
                b2j.remove(&k);
            }
        }
        Self {
            a: a.chars().collect(),
            b: bv,
            b2j,
        }
    }

    fn find_longest_match(
        &self,
        alo: usize,
        ahi: usize,
        blo: usize,
        bhi: usize,
    ) -> (usize, usize, usize) {
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for i in alo..ahi {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = self.b2j.get(&self.a[i]) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = if j > 0 {
                        j2len.get(&(j - 1)).copied().unwrap_or(0)
                    } else {
                        0
                    } + 1;
                    newj2len.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = newj2len;
        }
        // Extend over non-junk (`isjunk=None`, so every char extends here;
        // the junk loops below are dead code upstream too for these calls).
        while besti > alo && bestj > blo && self.a[besti - 1] == self.b[bestj - 1] {
            besti -= 1;
            bestj -= 1;
            bestsize += 1;
        }
        while besti + bestsize < ahi
            && bestj + bestsize < bhi
            && self.a[besti + bestsize] == self.b[bestj + bestsize]
        {
            bestsize += 1;
        }
        (besti, bestj, bestsize)
    }

    fn matching_blocks(&self) -> Vec<(usize, usize, usize)> {
        let (la, lb) = (self.a.len(), self.b.len());
        let mut queue = vec![(0, la, 0, lb)];
        let mut blocks = Vec::new();
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let (i, j, k) = self.find_longest_match(alo, ahi, blo, bhi);
            if k > 0 {
                blocks.push((i, j, k));
                if alo < i && blo < j {
                    queue.push((alo, i, blo, j));
                }
                if i + k < ahi && j + k < bhi {
                    queue.push((i + k, ahi, j + k, bhi));
                }
            }
        }
        blocks.sort();
        // Collapse adjacent blocks.
        let mut non_adjacent = Vec::new();
        let (mut i1, mut j1, mut k1) = (0usize, 0usize, 0usize);
        for (i2, j2, k2) in blocks {
            if i1 + k1 == i2 && j1 + k1 == j2 {
                k1 += k2;
            } else {
                if k1 > 0 {
                    non_adjacent.push((i1, j1, k1));
                }
                i1 = i2;
                j1 = j2;
                k1 = k2;
            }
        }
        if k1 > 0 {
            non_adjacent.push((i1, j1, k1));
        }
        non_adjacent.push((la, lb, 0));
        non_adjacent
    }

    fn ratio(&self) -> f64 {
        let matches: usize = self.matching_blocks().iter().map(|&(_, _, k)| k).sum();
        let len = self.a.len() + self.b.len();
        if len > 0 {
            2.0 * matches as f64 / len as f64
        } else {
            1.0
        }
    }

    fn get_opcodes(&self) -> Vec<(OpTag, usize, usize, usize, usize)> {
        let mut ops = Vec::new();
        let (mut i, mut j) = (0usize, 0usize);
        for (ai, bi, size) in self.matching_blocks() {
            let tag = if i < ai && j < bi {
                Some(OpTag::Replace)
            } else if i < ai {
                Some(OpTag::Delete)
            } else if j < bi {
                Some(OpTag::Insert)
            } else {
                None
            };
            if let Some(t) = tag {
                ops.push((t, i, ai, j, bi));
            }
            i = ai + size;
            j = bi + size;
            if size > 0 {
                ops.push((OpTag::Equal, ai, i, bi, j));
            }
        }
        ops
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpTag {
    Equal,
    Replace,
    Delete,
    Insert,
}

fn sequence_ratio(a: &str, b: &str) -> f64 {
    SequenceMatcher::new(a, b).ratio()
}

/// The note for an edit whose span was found by a similarity strategy, else None.
///
/// Those strategies accept a window whose lines only resemble the search text,
/// so the spliced span can land a line off. The normalizing strategies still
/// match every line, so their boundaries are exact. Post-write verification
/// cannot catch a shifted span: it only confirms the new content landed.
pub fn boundary_note(strategies: &[Option<&str>], target: &str, where_: &str) -> Option<String> {
    let mut used: Vec<&str> = Vec::new();
    for s in strategies {
        if let Some(name) = s {
            if SIMILARITY_STRATEGIES.contains(name) && !used.contains(name) {
                used.push(*name);
            }
        }
    }
    if used.is_empty() {
        return None;
    }
    Some(format!(
        "Non-exact match (strategy: {}){}. The edit span was located approximately, not matched to {} literal boundaries \u{2014} review the diff below to confirm the change landed exactly where intended (a shifted boundary can duplicate or drop a line just outside the edited region).",
        used.join(", "),
        where_,
        target
    ))
}

// ── Orchestrator ─────────────────────────────────────────────────────────

/// True when the edit is already present (re-sent edit -> success-shaped no-op).
/// Conservative: `new_string` non-trivial (>= 8 chars) and present EXACTLY;
/// `old_string` gone.
pub fn is_already_applied(content: &str, old_string: &str, new_string: &str) -> bool {
    if new_string.is_empty()
        || new_string.trim().chars().count() < 8
        || !content.contains(new_string)
    {
        return false;
    }
    old_string == new_string || !content.contains(old_string)
}

fn span_text(chars: &[char], span: Span) -> String {
    chars[span.0..span.1].iter().collect()
}

/// Render up to `cap` match positions as `L<line>: <snippet>` rows.
fn format_match_locations(content: &str, matches: &[Span], cap: usize) -> String {
    let chars: Vec<char> = content.chars().collect();
    let mut rows = Vec::new();
    for &(start, _) in matches.iter().take(cap) {
        let line_no = chars[..start].iter().filter(|&&c| c == '\n').count() + 1;
        let line_start = chars[..start]
            .iter()
            .rposition(|&c| c == '\n')
            .map(|p| p + 1)
            .unwrap_or(0);
        let line_end = chars[line_start..]
            .iter()
            .position(|&c| c == '\n')
            .map(|p| line_start + p)
            .unwrap_or(chars.len());
        let mut snippet: String = chars[line_start..line_end].iter().collect();
        snippet = snippet.trim().to_string();
        if snippet.chars().count() > 80 {
            snippet = snippet.chars().take(77).collect::<String>() + "...";
        }
        rows.push(format!("  L{line_no}: {snippet}"));
    }
    let extra = matches.len().saturating_sub(cap.min(matches.len()));
    if extra > 0 {
        rows.push(format!("  ... and {extra} more"));
    }
    rows.join("\n")
}

type ChainOutcome = (String, usize, Option<String>, Option<String>);

/// Find and replace via the strategy chain.
///
/// Returns `(new_content, match_count, strategy_name, error)`; on failure
/// `(content, 0, None, error)`. A successful escape correction is appended
/// to `correction_notes` when supplied by a tool caller.
pub fn fuzzy_find_and_replace(
    content: &str,
    old_string: &str,
    new_string: &str,
    replace_all: bool,
    mut correction_notes: Option<&mut Vec<String>>,
) -> ChainOutcome {
    if old_string.is_empty() {
        // Actionable recovery text: a terse "cannot be empty" leaves the model
        // re-sending the identical call until the loop detector kills the run.
        return (
            content.to_string(),
            0,
            None,
            Some(
                "old_string is empty \u{2014} nothing to match. Set old_string to the exact existing text the replacement should replace (read the file first if unsure). To create a new file or fully rewrite one, use write_file instead. Do not re-send this call unchanged."
                    .to_string(),
            ),
        );
    }
    if old_string.trim().is_empty() {
        // Whitespace-only anchors match trivially and mass-replace or
        // ambiguity-error; never meaningful.
        return (
            content.to_string(),
            0,
            None,
            Some(
                "old_string is only whitespace \u{2014} provide non-blank text to match. Set it to the exact existing text the replacement should replace (read the file first if unsure). Do not re-send this call unchanged."
                    .to_string(),
            ),
        );
    }
    // All consumers, including validation and approval previews, use the
    // same correction policy before a fuzzy strategy can match ambiguous text.
    let (old_fixed, new_fixed, correction_note) =
        match maybe_correct_escape_drift(old_string, new_string, content) {
            Ok(v) => v,
            Err(exc) => return (content.to_string(), 0, None, Some(exc)),
        };
    if old_fixed == new_fixed {
        return (
            content.to_string(),
            0,
            None,
            Some(IDENTICAL_STRINGS_ERROR.to_string()),
        );
    }

    // A raw precise match wins (the file may really hold `N|` text). Otherwise
    // a read_file gutter paste is stripped BEFORE any similarity strategy
    // sees it: a `41|` prefix barely moves per-line similarity, so
    // context_aware would accept the raw paste and write the prefixes into
    // the file.
    let precise = precise_strategies();
    let mut result = run_strategy_chain(content, &old_fixed, &new_fixed, replace_all, &precise);
    let mut stripped: Option<(String, GutterTier)> = None;
    if result.is_none() {
        stripped = gutter_stripped_old(content, &old_fixed);
    }
    if result.is_none() && stripped.is_some() {
        let (stripped_old, tier) = stripped.as_ref().expect("checked");
        let notes: Option<&mut Vec<String>> =
            correction_notes.as_mut().map(|v| &mut ***v);
        result = gutter_recovery(content, stripped_old, tier, &new_fixed, replace_all, notes);
    } else if result.is_none() {
        result = run_strategy_chain(
            content,
            &old_fixed,
            &new_fixed,
            replace_all,
            &similarity_strategies(),
        );
    }
    match result {
        None => {
            note_edit_match(None, Some("no_match"));
            let mut error = "Could not find a match for old_string in the file".to_string();
            if stripped.is_some() {
                error.push_str(GUTTER_MISS_SUFFIX);
            }
            (content.to_string(), 0, None, Some(error))
        }
        Some((new_content, count, strategy, error)) => {
            if let (None, Some(note), Some(notes)) =
                (&error, correction_note, correction_notes.as_mut())
            {
                notes.push(note);
            }
            (new_content, count, strategy, error)
        }
    }
}

/// Apply the first strategy in `strategies` that matches; None when none does.
fn run_strategy_chain(
    content: &str,
    old_string: &str,
    new_string: &str,
    replace_all: bool,
    strategies: &[(&str, fn(&str, &str) -> Vec<Span>)],
) -> Option<ChainOutcome> {
    for (strategy_name, strategy_fn) in strategies {
        let matches = strategy_fn(content, old_string);
        if matches.is_empty() {
            continue;
        }

        if matches.len() > 1 && !replace_all {
            note_edit_match(None, Some("ambiguous"));
            let locations = format_match_locations(content, &matches, 5);
            return Some((
                content.to_string(),
                0,
                None,
                Some(format!(
                    "Found {} matches for old_string. Provide more context to make it unique, or use replace_all=True. Matches:\n{locations}",
                    matches.len()
                )),
            ));
        }
        if replace_all && matches.len() > 1 && SIMILARITY_STRATEGIES.contains(strategy_name) {
            note_edit_match(None, Some("ambiguous"));
            return Some((
                content.to_string(),
                0,
                None,
                Some(format!(
                    "Found {} approximate matches via the '{strategy_name}' strategy; replace_all only applies to exact matches. Provide the precise text (whitespace included) so an exact/line-trimmed match can be made.",
                    matches.len()
                )),
            ));
        }

        // Non-exact matches came through some normalization, so new_string may
        // carry serialization drift the file doesn't have.
        if *strategy_name != "exact" {
            if let Some(drift_err) = detect_escape_drift(content, &matches, old_string, new_string)
            {
                return Some((content.to_string(), 0, None, Some(drift_err)));
            }
        }

        let effective_new = maybe_unescape_new_string(new_string, content, &matches, old_string);
        let unicode_plan = if *strategy_name == "unicode_normalized" {
            Some(unicode_edit_plan(old_string, &effective_new))
        } else {
            None
        };
        let new_content = apply_replacements(
            content,
            &matches,
            &effective_new,
            if *strategy_name != "exact" {
                Some(old_string)
            } else {
                None
            },
            unicode_plan.as_ref(),
        );
        note_edit_match(Some(*strategy_name), None);
        return Some((
            new_content,
            matches.len(),
            Some(strategy_name.to_string()),
            None,
        ));
    }
    None
}

// ── read_file gutter recovery ────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GutterTier {
    WholeLine,
    Precise,
}

/// `text` minus a read_file `N|` gutter, or None when it is not a verbatim paste.
///
/// EVERY non-blank line carries the gutter, there are at least
/// `min_numbered`, and the numbers run strictly consecutively (blank lines
/// may lose their prefix in a re-paste but still consume a number).
fn strip_line_number_gutter(text: &str, min_numbered: usize) -> Option<String> {
    let mut stripped: Vec<&str> = Vec::new();
    let mut expected: Option<u64> = None;
    let mut numbered: usize = 0;
    for line in text.split('\n') {
        let mut cur = line;
        match GUTTER_LINE.captures(line) {
            Some(caps) => {
                let m = caps.get(0).expect("full gutter match");
                debug_assert_eq!(m.start(), 0);
                let n: u64 = caps[1].parse().ok()?;
                if expected.map_or(false, |e| n != e) {
                    return None;
                }
                expected = Some(n);
                numbered += 1;
                cur = &line[m.end()..];
            }
            None => {
                if !line.trim().is_empty() {
                    return None;
                }
            }
        }
        if let Some(e) = expected {
            expected = Some(e.checked_add(1)?);
        }
        stripped.push(cur);
    }
    if numbered >= min_numbered {
        Some(stripped.join("\n"))
    } else {
        None
    }
}

/// `(old_string minus a read_file gutter, strategies allowed to match it)`;
/// None when it has none, strips to whitespace, or the file itself has
/// gutter-shaped lines (the pipes may be real content).
///
/// A single numbered line is only matched as a whole line: a bare `2|4`
/// stripped to `4` must not land inside `a = 4`.
fn gutter_stripped_old(content: &str, old_string: &str) -> Option<(String, GutterTier)> {
    let stripped_old = strip_line_number_gutter(old_string, 1)?;
    if stripped_old.trim().is_empty() || GUTTER_LINE.is_match(content) {
        return None;
    }
    if strip_line_number_gutter(old_string, 2).is_none() {
        Some((stripped_old, GutterTier::WholeLine))
    } else {
        Some((stripped_old, GutterTier::Precise))
    }
}

/// Match a gutter-stripped old_string; None when no precise strategy matches.
///
/// Only the exact/normalizing strategies may match the stripped text: a
/// similarity match of a guessed anchor is how an edit lands on the wrong
/// region.
fn gutter_recovery(
    content: &str,
    stripped_old: &str,
    tier: &GutterTier,
    new_string: &str,
    replace_all: bool,
    correction_notes: Option<&mut Vec<String>>,
) -> Option<ChainOutcome> {
    // old_string already qualified, so one numbered line is enough for new_string
    // (deleting all but one line of the pasted block is an ordinary edit).
    let stripped_new: String = match strip_line_number_gutter(new_string, 1) {
        Some(s) => s,
        None => {
            if GUTTER_LINE.is_match(new_string) {
                note_edit_match(None, Some("no_match"));
                return Some((
                    content.to_string(),
                    0,
                    None,
                    Some(GUTTER_NEW_STRING_ERROR.to_string()),
                ));
            }
            new_string.to_string()
        }
    };
    if stripped_old == stripped_new.as_str() {
        return Some((
            content.to_string(),
            0,
            None,
            Some(IDENTICAL_STRINGS_ERROR.to_string()),
        ));
    }
    let tier_strats: Vec<(&str, fn(&str, &str) -> Vec<Span>)> = match tier {
        GutterTier::WholeLine => whole_line_strategies(),
        GutterTier::Precise => precise_strategies(),
    };
    let result = run_strategy_chain(content, stripped_old, &stripped_new, replace_all, &tier_strats);
    if let Some((_, _, _, None)) = &result {
        if let Some(notes) = correction_notes {
            notes.push(GUTTER_STRIPPED_NOTE.to_string());
        }
    }
    result
}

/// Report to shared metrics which strategy landed (or why none did); a no-op
/// unless a metered patch tool call is in progress. No-op in this port.
fn note_edit_match(_strategy: Option<&str>, _miss: Option<&str>) {}

// ── Escape-drift guards ──────────────────────────────────────────────────

/// Error string when a literal two-character `\n` in the arguments stands in
/// for a real line break in the file (arguments JSON-escaped one extra time).
fn detect_newline_literal_drift(
    content_chars: &[char],
    matches: &[Span],
    old_string: &str,
    new_string: &str,
) -> Option<String> {
    if !new_string.contains("\\n") {
        return None;
    }
    let old_literals = old_string.matches("\\n").count();
    for &(s, e) in matches {
        let region = span_text(content_chars, (s, e));
        if region.contains('\n') && old_literals > region.matches("\\n").count() {
            return Some(
                "Escape-drift detected: old_string contains more literal '\\\\n' sequences than the matched region of the file, which has real line breaks there instead. This is almost always a tool-call serialization artifact where a line break got escaped one extra time; new_string would write it as backslash + n. Re-read the file with read_file and pass old_string/new_string with actual line breaks, keeping only the '\\\\n' sequences that appear literally in the file."
                    .to_string(),
            );
        }
    }
    None
}

/// Error string when new_string carries tool-call escape artifacts, else None:
/// `\'`/`\"` in both strings but not the matched region, doubled backslash
/// runs, or a literal `\n` standing in for a real line break.
fn detect_escape_drift(
    content: &str,
    matches: &[Span],
    old_string: &str,
    new_string: &str,
) -> Option<String> {
    let has_quote_suspects = new_string.contains("\\'") || new_string.contains("\\\"");
    if !has_quote_suspects && !old_string.contains('\\') {
        return None;
    }

    let content_chars: Vec<char> = content.chars().collect();
    let matched_regions: String = matches
        .iter()
        .map(|&sp| span_text(&content_chars, sp))
        .collect::<Vec<_>>()
        .concat();
    if has_quote_suspects {
        for suspect in ["\\'", "\\\""] {
            if new_string.contains(suspect)
                && old_string.contains(suspect)
                && !matched_regions.contains(suspect)
            {
                // `suspect` is backslash + quote; render like Python `!r`.
                let shown = if suspect == "\\'" {
                    "\"\\\\'\""
                } else {
                    "'\\\\\"'"
                };
                let plain = if suspect == "\\'" { "\"'\"" } else { "'\"'" };
                return Some(format!(
                    "Escape-drift detected: old_string and new_string contain the literal sequence {shown} but the matched region of the file does not. This is almost always a tool-call serialization artifact where an apostrophe or quote got prefixed with a spurious backslash. Re-read the file with read_file and pass old_string/new_string without backslash-escaping {plain} characters."
                ));
            }
        }
    }
    if let Some(err) = detect_newline_literal_drift(&content_chars, matches, old_string, new_string)
    {
        return Some(err);
    }
    detect_backslash_doubling(&matched_regions, old_string, new_string)
}

/// Lengths of maximal backslash runs in `s`, in order.
fn backslash_runs(s: &str) -> Vec<usize> {
    let mut runs = Vec::new();
    let mut cur = 0usize;
    for ch in s.chars() {
        if ch == '\\' {
            cur += 1;
        } else if cur > 0 {
            runs.push(cur);
            cur = 0;
        }
    }
    if cur > 0 {
        runs.push(cur);
    }
    runs
}

/// Detect old_string whose every backslash run is exactly 2x the file's
/// (arguments JSON-escaped one extra time).
fn detect_backslash_doubling(
    matched_regions: &str,
    old_string: &str,
    new_string: &str,
) -> Option<String> {
    let old_runs = backslash_runs(old_string);
    let file_runs = backslash_runs(matched_regions);
    if old_runs.is_empty()
        || file_runs.is_empty()
        || old_runs.len() != file_runs.len()
        || old_runs == file_runs
        || !old_runs
            .iter()
            .zip(file_runs.iter())
            .all(|(o, f)| *o == *f * 2)
        || !(file_runs.iter().any(|&f| f >= 2) || file_runs.len() >= 2)
        || backslash_runs(new_string) == file_runs
    {
        return None;
    }
    Some(
        "Escape-drift detected: every backslash run in old_string is exactly twice as long as in the matched region of the file (e.g. the file has `\\\\` where old_string has `\\\\\\\\`). The tool-call arguments were JSON-escaped one extra time; applying new_string verbatim would double every backslash in the file. Re-read the file with read_file and resend old_string/new_string with the backslash counts exactly as they appear in the file."
            .to_string(),
    )
}

/// Whether `s` holds a CR not followed by LF (mirrors `\r(?!\n)`).
fn has_bare_cr(s: &str) -> bool {
    let v: Vec<char> = s.chars().collect();
    v.iter().enumerate().any(|(i, &c)| {
        c == '\r' && (i + 1 >= v.len() || v[i + 1] != '\n')
    })
}

/// Convert literal `\t`/`\r` in new_string to control chars, per sequence,
/// only when the matched region holds the real char AND old_string carries it
/// (real, or as the same literal escape).
fn maybe_unescape_new_string(
    new_string: &str,
    content: &str,
    matches: &[Span],
    old_string: &str,
) -> String {
    if !new_string.contains("\\t") && !new_string.contains("\\r") {
        return new_string.to_string();
    }
    let content_chars: Vec<char> = content.chars().collect();
    let matched_regions: String = matches
        .iter()
        .map(|&sp| span_text(&content_chars, sp))
        .collect::<Vec<_>>()
        .concat();
    let mut out = new_string.to_string();
    // (literal escape, control char, how old_string shows it typed the real char).
    // A CR of a CRLF line ending is no evidence: an LF old_string matches CRLF
    // lines, and a CR inside `\r\n` is the file's line ending, not text the
    // model meant. `\n` is excluded: it would mangle source literals.
    if out.contains("\\t")
        && matched_regions.contains('\t')
        && (old_string.contains("\\t") || old_string.contains('\t'))
    {
        out = out.replace("\\t", "\t");
    }
    if out.contains("\\r")
        && matched_regions.contains('\r')
        && (old_string.contains("\\r") || has_bare_cr(old_string))
    {
        out = out.replace("\\r", "\r");
    }
    out
}

// ── Escape-drift autocorrect ─────────────────────────────────────────────
// Conservative correction before shared fuzzy matching (mirrors
// tools/escape_drift_autocorrect.py, embedded so this module stays
// self-contained). Corrections require the corrected `old_string` to appear
// verbatim in the file.

/// Replace every maximal run of backslashes with half its length.
fn halve_backslash_runs(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut run = 0usize;
    for ch in s.chars() {
        if ch == '\\' {
            run += 1;
        } else {
            for _ in 0..run / 2 {
                out.push('\\');
            }
            run = 0;
            out.push(ch);
        }
    }
    for _ in 0..run / 2 {
        out.push('\\');
    }
    out
}

/// Halve a verified doubled anchor only when the replacement is backslash-free.
fn maybe_correct_backslash_doubling(
    old_string: &str,
    new_string: &str,
    content: &str,
) -> Result<(String, String), String> {
    if !old_string.contains('\\') || content.contains(old_string) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }
    if !backslash_runs(old_string).iter().all(|&r| r % 2 == 0) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }
    let halved_old = halve_backslash_runs(old_string);
    if !content.contains(&halved_old) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }
    if new_string.contains('\\') {
        return Err("Escape-drift detected: halving old_string's backslashes matches the file, but correcting new_string could remove intentional backslashes. Re-read the file and resend old_string/new_string with their intended escaping.".to_string());
    }
    Ok((halved_old, new_string.to_string()))
}

/// Un-escape a spurious backslash before a quote character: `\'` -> `'`.
fn strip_spurious_quote_escapes(s: &str) -> String {
    s.replace("\\'", "'").replace("\\\"", "\"")
}

/// True when every escaped quote in `strings` is attributable to the wire artifact.
fn quote_escapes_all_spurious(strings: &[&str]) -> bool {
    for &quote in &['\'', '"'] {
        let needle = format!("\\{quote}");
        if !strings.iter().any(|s| s.contains(&needle)) {
            continue;
        }
        for s in strings {
            let v: Vec<char> = s.chars().collect();
            for (i, &c) in v.iter().enumerate() {
                if c == quote {
                    let mut run = 0usize;
                    let mut k = i;
                    while k > 0 && v[k - 1] == '\\' {
                        run += 1;
                        k -= 1;
                    }
                    if run != 1 {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// Return a corrected `(old_string, new_string)` if a spurious
/// backslash-before-quote artifact is detected AND verified against the
/// file's actual content; otherwise unchanged.
fn maybe_correct_quote_escaping(
    old_string: &str,
    new_string: &str,
    content: &str,
) -> Result<(String, String), String> {
    let has_quote_suspect = (old_string.contains("\\'") && new_string.contains("\\'"))
        || (old_string.contains("\\\"") && new_string.contains("\\\""));
    if !has_quote_suspect || content.contains(old_string) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }
    if !quote_escapes_all_spurious(&[old_string, new_string]) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }
    let stripped_old = strip_spurious_quote_escapes(old_string);
    if !content.contains(&stripped_old) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }
    // Only old_string is checked against the file, so only the quote kinds it
    // escapes are proven drift.
    let mut unproven: Vec<String> = Vec::new();
    for q in ['\'', '"'] {
        let needle = format!("\\{q}");
        if new_string.contains(&needle) && !old_string.contains(&needle) {
            unproven.push(needle);
        }
    }
    if !unproven.is_empty() {
        return Err(format!(
            "Escape-drift detected: removing the spurious quote escapes in old_string matches the file, but new_string also contains {}, which old_string gives no evidence for. Re-read the file and resend old_string/new_string with their intended escaping.",
            unproven.join(" and ")
        ));
    }
    Ok((
        stripped_old,
        strip_spurious_quote_escapes(new_string),
    ))
}

/// Apply whichever escape-drift auto-correction (if any) is verified against
/// the file's actual content. Returns `(corrected_old, corrected_new, note)`.
fn maybe_correct_escape_drift(
    old_string: &str,
    new_string: &str,
    content: &str,
) -> Result<(String, String, Option<String>), String> {
    let (corrected_old, corrected_new) = maybe_correct_quote_escaping(old_string, new_string, content)?;
    if corrected_old != old_string {
        return Ok((
            corrected_old,
            corrected_new,
            Some(
                "escape-drift auto-corrected: stripped a spurious backslash before a quote/apostrophe in old_string/new_string (a JSON-double-escaping wire artifact) before matching."
                    .to_string(),
            ),
        ));
    }
    let (corrected_old, corrected_new) =
        maybe_correct_backslash_doubling(old_string, new_string, content)?;
    if corrected_old != old_string {
        return Ok((
            corrected_old,
            corrected_new,
            Some(
                "escape-drift auto-corrected: halved doubled backslash runs in old_string before matching; new_string has no backslashes and was left unchanged."
                    .to_string(),
            ),
        ));
    }
    Ok((
        old_string.to_string(),
        new_string.to_string(),
        None,
    ))
}

// ── Replacement shaping ──────────────────────────────────────────────────

/// Leading spaces/tabs of a line.
fn leading_whitespace(line: &str) -> &str {
    let idx = line
        .char_indices()
        .find(|(_, c)| *c != ' ' && *c != '\t')
        .map(|(i, _)| i)
        .unwrap_or(line.len());
    &line[..idx]
}

/// First line with non-blank text.
fn first_meaningful_line(text: &str) -> Option<&str> {
    text.split('\n').find(|line| !line.trim().is_empty())
}

/// Whether text outside the match precedes its first non-blank line.
///
/// Leading newlines and blank lines do not make an anchor partial-line: the
/// first code line can still be captured in full and need indentation
/// adjustment.
fn match_starts_mid_line(content: &str, start: usize, end: usize) -> bool {
    let chars: Vec<char> = content.chars().collect();
    let region = span_text(&chars, (start, end));
    let mut first_line_start = start;
    for line in region.split('\n') {
        if !line.trim().is_empty() {
            let line_start = chars[..first_line_start]
                .iter()
                .rposition(|&c| c == '\n')
                .map(|p| p + 1)
                .unwrap_or(0);
            let between = span_text(&chars, (line_start, first_line_start));
            return !between.trim_matches(|c| c == ' ' || c == '\t' || c == '\r').is_empty();
        }
        first_line_start += line.chars().count() + 1;
    }
    false
}

/// Re-anchor `new_string`'s indentation onto the file's actual base indent
/// after a non-exact match: swap the LLM base prefix (first non-blank
/// old_string line) for the file's, preserving relative nesting.
fn reindent_replacement(
    file_region: &str,
    old_string: &str,
    new_string: &str,
    starts_mid_line: bool,
) -> String {
    if new_string.is_empty() || starts_mid_line {
        return new_string.to_string();
    }
    let old_first = first_meaningful_line(old_string);
    let file_first = first_meaningful_line(file_region);
    let (old_first, file_first) = match (old_first, file_first) {
        (Some(o), Some(f)) => (o, f),
        _ => return new_string.to_string(),
    };
    let old_indent = leading_whitespace(old_first).to_string();
    let file_indent = leading_whitespace(file_first).to_string();
    if old_indent == file_indent {
        return new_string.to_string();
    }

    let mut out_lines: Vec<String> = Vec::new();
    for line in new_string.split('\n') {
        if line.trim().is_empty() {
            out_lines.push(line.to_string());
        } else if leading_whitespace(line).starts_with(old_indent.as_str()) {
            out_lines.push(file_indent.clone() + &line[old_indent.len()..]);
        } else {
            out_lines.push(file_indent.clone() + line.trim_start_matches([' ', '\t']));
        }
    }
    out_lines.join("\n")
}

type UnicodePlan = (String, Vec<(OpTag, usize, usize, usize, usize)>);

/// `(normalized old, old->new opcodes)`: independent of the file region, so
/// a replace_all computes it once for every match.
fn unicode_edit_plan(old_string: &str, new_string: &str) -> UnicodePlan {
    let norm_old = unicode_normalize(old_string);
    let opcodes = SequenceMatcher::new(&norm_old, new_string).get_opcodes();
    (norm_old, opcodes)
}

/// Apply only the old->new edits onto `file_region`'s original (Unicode)
/// text, so a unicode_normalized match doesn't flatten the file's
/// em-dashes/smart quotes.
fn preserve_unicode_in_replacement(
    file_region: &str,
    new_string: &str,
    plan: &UnicodePlan,
) -> String {
    let (norm_old, opcodes) = plan;
    if *norm_old != unicode_normalize(file_region) {
        // Strategy shouldn't have fired; fall back.
        return new_string.to_string();
    }
    let file_orig_to_norm = build_orig_to_norm_map(file_region);
    let region_chars: Vec<char> = file_region.chars().collect();
    let new_chars: Vec<char> = new_string.chars().collect();

    let mut result_parts = String::new();
    for (tag, i1, i2, j1, j2) in opcodes {
        match tag {
            OpTag::Equal => {
                // The original char owning norm index i1, even one inside a
                // multi-char expansion (em-dash -> '--').
                let orig_start = bisect_right(&file_orig_to_norm, *i1).saturating_sub(1);
                let orig_end = norm_end_to_orig(&file_orig_to_norm, orig_start, *i2);
                result_parts.push_str(&span_text(&region_chars, (orig_start, orig_end)));
            }
            OpTag::Delete => {}
            _ => result_parts.push_str(&span_text(&new_chars, (*j1, *j2))),
        }
    }
    result_parts
}

/// Splice `new_string` over each span (end-to-start so offsets stay valid);
/// `old_string` non-None (non-exact match) re-indents it per region, and
/// `unicode_plan` (unicode_normalized match) keeps each region's typography.
fn apply_replacements(
    content: &str,
    matches: &[Span],
    new_string: &str,
    old_string: Option<&str>,
    unicode_plan: Option<&UnicodePlan>,
) -> String {
    let chars: Vec<char> = content.chars().collect();
    let mut result = chars.clone();
    let mut ordered: Vec<Span> = matches.to_vec();
    ordered.sort_by_key(|&(s, _)| std::cmp::Reverse(s));
    for (s, e) in ordered {
        let mut adjusted = new_string.to_string();
        if let Some(old) = old_string {
            let region = span_text(&chars, (s, e));
            if let Some(plan) = unicode_plan {
                // Each occurrence may use different typographic characters even
                // though all normalize to the same old_string.
                adjusted = preserve_unicode_in_replacement(&region, &adjusted, plan);
            }
            adjusted = reindent_replacement(
                &region,
                old,
                &adjusted,
                match_starts_mid_line(content, s, e),
            );
        }
        let new_chars: Vec<char> = adjusted.chars().collect();
        result.splice(s..e, new_chars);
    }
    result.iter().collect()
}

// ── "Did you mean?" diagnostics ──────────────────────────────────────────

/// Render the leading whitespace run visibly (→ = tab, · = space).
fn visualize_whitespace(line: &str) -> String {
    let stripped = line.trim_start_matches([' ', '\t']);
    let prefix = &line[..line.len() - stripped.len()];
    prefix.replace('\t', "\u{2192}").replace(' ', "\u{00b7}") + stripped
}

/// Split like Python `str.splitlines` for `\r\n` / `\r` / `\n`.
fn splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' || bytes[i] == b'\n' {
            out.push(&s[start..i]);
            if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 1;
            }
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Numbered snippets of the lines most similar to old_string's anchor line.
pub fn find_closest_lines(
    old_string: &str,
    content: &str,
    context_lines: usize,
    max_results: usize,
) -> String {
    if old_string.is_empty() || content.is_empty() {
        return String::new();
    }
    let old_lines = splitlines(old_string);
    let content_lines = splitlines(content);
    if old_lines.is_empty() || content_lines.is_empty() {
        return String::new();
    }

    let anchor: &str = {
        let first = old_lines[0].trim();
        if !first.is_empty() {
            first
        } else {
            match old_lines.iter().map(|l| l.trim()).find(|s| !s.is_empty()) {
                Some(s) => s,
                None => return String::new(),
            }
        }
    };
    if anchor.is_empty() {
        return String::new();
    }

    let mut scored: Vec<(f64, usize)> = content_lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(i, line)| (sequence_ratio(anchor, line.trim()), i))
        .collect();
    // Stable descending sort (ties keep file order, like Python's sort).
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let top: Vec<(f64, usize)> = scored
        .into_iter()
        .filter(|(r, _)| *r > 0.3)
        .take(max_results)
        .collect();
    if top.is_empty() {
        return String::new();
    }

    let mut parts = Vec::new();
    let mut seen_ranges = HashSet::new();
    for &(_, line_idx) in &top {
        let start = line_idx.saturating_sub(context_lines);
        let end = (line_idx + old_lines.len() + context_lines).min(content_lines.len());
        if !seen_ranges.insert((start, end)) {
            continue;
        }
        let block: Vec<String> = (start..end)
            .map(|j| format!("{:4}| {}", j + 1, content_lines[j]))
            .collect();
        parts.push(block.join("\n"));
    }
    let mut result = parts.join("\n---\n");

    // Whitespace-shaped miss: best line equals the anchor once stripped. Show
    // both with visible leading whitespace so the model copies the file's.
    let best_line = content_lines[top[0].1];
    if best_line.trim() == anchor && best_line != old_lines[0] {
        result.push_str(&format!(
            "\n\nWhitespace difference detected (\u{2192} = tab, \u{00b7} = space):\n  file has: {}\n  you sent: {}\nUse the exact whitespace shown in 'file has'.",
            visualize_whitespace(best_line),
            visualize_whitespace(old_lines[0])
        ));
    }
    result
}

/// `"\n\nDid you mean..."` snippet for plain no-match errors, else `""`
/// (ambiguous / escape-drift / identical errors also have `match_count == 0`
/// but a hint would mislead).
pub fn format_no_match_hint(
    error: Option<&str>,
    match_count: usize,
    old_string: &str,
    content: &str,
) -> String {
    match error {
        Some(e) if match_count == 0 && e.starts_with("Could not find") => {
            let hint = find_closest_lines(old_string, content, 2, 3);
            if hint.is_empty() {
                String::new()
            } else {
                format!("\n\nDid you mean one of these sections?\n{hint}")
            }
        }
        _ => String::new(),
    }
}
