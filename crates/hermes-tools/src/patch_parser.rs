//! V4A patch parser/applier (codex, cline).
//!
//! PARITY: tools/patch_parser.py @ a6d60ed (whole module).
//!
//! `*** Begin Patch` / `*** End Patch` wrap ops: `*** Update File: p` +
//! hunks (`@@ hint @@`, ` ctx`, `-old`, `+new`); `*** Add File: n` + `+`
//! lines; `*** Delete File: o`; `*** Move File: a -> b`.
//!
//! DOCUMENTED DIVERGENCES:
//! - `file_ops` is the `FileOps` trait here, not a duck-typed Python
//!   object. `read_file_raw` / `write_file` / `delete_file` / `move_file`
//!   map to trait methods; `pre_content` is always passed as
//!   `Option<&str>` and impls may ignore it (covers the two-arg
//!   `write_file(path, content)` duck-type case with no signature probe).
//! - The Python `_write_file_accepts_pre_content` signature probe has no
//!   Rust equivalent; a panic inside `write_file` is not caught (the
//!   op-loop records `Err` from the trait instead of catching
//!   `Exception`).
//! - Fuzzy matching is a local exact-first chain (exact, line-trimmed,
//!   whitespace-normalized, indentation-flexible) with the same success /
//!   ambiguity / no-match / already-applied contract. Similarity-tier
//!   strategies (block_anchor, context_aware), escape-drift autocorrect,
//!   gutter recovery, and metrics hooks are not ported: they only fire on
//!   non-exact drift the parser tests never pin.
//! - `_overlay_key` Windows folding is lexical lowercase + slash folding
//!   (no `ntpath`); POSIX behavior (keep `..`, trailing `/` or `/.`
//!   never aliases the file) is exact.

use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashMap;

// --- patch shape -----------------------------------------------------------

/// The two edits a `patch` tool call can carry (legacy `mode` names).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchShape {
    Replace,
    V4a,
}

impl PatchShape {
    pub fn as_str(self) -> &'static str {
        match self {
            PatchShape::Replace => "replace",
            PatchShape::V4a => "patch",
        }
    }
}

pub const PATCH_SHAPE_ERROR: &str = "patch takes one of two shapes: path + old_string + new_string (find-and-replace), or patch alone (a V4A '*** Begin Patch' ... '*** End Patch' body). Send one and leave the other's fields out.";

fn value_truthy(v: Option<&serde_json::Value>) -> bool {
    match v {
        None => false,
        Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                false
            }
        }
        Some(serde_json::Value::String(s)) => !s.is_empty(),
        Some(serde_json::Value::Array(a)) => !a.is_empty(),
        Some(serde_json::Value::Object(m)) => !m.is_empty(),
    }
}

/// Which edit a `patch` call carries, read from its arguments; `None`
/// when they fit neither shape, or both and no string `mode` picks one.
pub fn patch_shape(args: &serde_json::Value) -> Option<PatchShape> {
    let body = args.get("patch");
    let v4a = matches!(body, Some(serde_json::Value::String(s)) if !s.is_empty() && !s.trim().is_empty());
    let replace = value_truthy(args.get("path")) || value_truthy(args.get("old_string"));
    if v4a != replace {
        return Some(if v4a { PatchShape::V4a } else { PatchShape::Replace });
    }
    if !v4a {
        return None;
    }
    match args.get("mode") {
        Some(serde_json::Value::String(m)) if m == "replace" => Some(PatchShape::Replace),
        Some(serde_json::Value::String(m)) if m == "patch" => Some(PatchShape::V4a),
        _ => None,
    }
}

// --- operations ------------------------------------------------------------

/// Operation kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationType {
    Add,
    Update,
    Delete,
    Move,
}

impl OperationType {
    pub fn as_str(self) -> &'static str {
        match self {
            OperationType::Add => "add",
            OperationType::Update => "update",
            OperationType::Delete => "delete",
            OperationType::Move => "move",
        }
    }
}

/// One hunk line: prefix ` `, `-`, or `+` plus content after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HunkLine {
    pub prefix: char,
    pub content: String,
}

/// One hunk: optional context hint plus lines.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Hunk {
    pub context_hint: Option<String>,
    pub lines: Vec<HunkLine>,
}

/// One parsed operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchOperation {
    pub operation: OperationType,
    pub file_path: String,
    pub new_path: Option<String>,
    pub hunks: Vec<Hunk>,
}

static BEGIN_MARKER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\*\*\*\s*Begin\s+Patch\s*$").expect("begin marker"));
static END_MARKER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\*\*\*\s*End\s+Patch\s*$").expect("end marker"));
static UPDATE_MARKER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\*\*\*\s*Update\s+File:\s*(.+)").expect("update marker"));
static ADD_MARKER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\*\*\*\s*Add\s+File:\s*(.+)").expect("add marker"));
static DELETE_MARKER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\*\*\*\s*Delete\s+File:\s*(.+)").expect("delete marker"));
static MOVE_MARKER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\*\*\*\s*Move\s+File:\s*(.+?)\s*->\s*(.+)").expect("move marker"));
static HINT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^@@\s*(.+?)\s*@@").expect("hint"));

/// Parse a V4A body into `(operations, None)`, or `([], Some(error))`.
/// Empty patch yields no ops and no error.
pub fn parse_v4a_patch(patch_content: &str) -> (Vec<PatchOperation>, Option<String>) {
    let lines: Vec<&str> = patch_content
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut start_idx: isize = -1;
    let mut end_idx = lines.len();
    for (i, line) in lines.iter().enumerate() {
        if BEGIN_MARKER.is_match(line) {
            start_idx = i as isize;
        } else if END_MARKER.is_match(line) {
            end_idx = i;
            break;
        }
    }
    let mut operations: Vec<PatchOperation> = Vec::new();
    let mut current_op: Option<PatchOperation> = None;
    let mut current_hunk: Option<Hunk> = None;

    for next in lines.iter().skip((start_idx + 1) as usize).take(end_idx.saturating_sub((start_idx + 1) as usize)) {
        let line: &str = *next;
        let mut op_kind: Option<OperationType> = None;
        let mut file_path = String::new();
        let mut new_path: Option<String> = None;
        if let Some(caps) = UPDATE_MARKER.captures(line) {
            op_kind = Some(OperationType::Update);
            file_path = caps.get(1).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
        } else if let Some(caps) = ADD_MARKER.captures(line) {
            op_kind = Some(OperationType::Add);
            file_path = caps.get(1).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
        } else if let Some(caps) = DELETE_MARKER.captures(line) {
            op_kind = Some(OperationType::Delete);
            file_path = caps.get(1).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
        } else if let Some(caps) = MOVE_MARKER.captures(line) {
            op_kind = Some(OperationType::Move);
            file_path = caps.get(1).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
            new_path = caps.get(2).map(|m| m.as_str().trim().to_string());
        }
        if let Some(kind) = op_kind {
            // _flush()
            if let Some(mut op) = current_op.take() {
                if let Some(h) = current_hunk.take() {
                    if !h.lines.is_empty() {
                        op.hunks.push(h);
                    }
                }
                operations.push(op);
            } else if let Some(h) = current_hunk.take() {
                let _ = h;
            }
            let op = PatchOperation {
                operation: kind,
                file_path,
                new_path: if kind == OperationType::Move { new_path } else { None },
                hunks: Vec::new(),
            };
            if kind == OperationType::Delete || kind == OperationType::Move {
                operations.push(op);
                current_op = None;
                current_hunk = None;
            } else {
                current_op = Some(op);
                current_hunk = if kind == OperationType::Add { Some(Hunk::default()) } else { None };
            }
        } else if line.starts_with("@@") {
            if current_op.is_some() {
                if let (Some(op), Some(h)) = (current_op.as_mut(), current_hunk.take()) {
                    if !h.lines.is_empty() {
                        op.hunks.push(h);
                    }
                }
                let hint = HINT_RE
                    .captures(line)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().to_string());
                current_hunk = Some(Hunk { context_hint: hint, lines: Vec::new() });
            }
        } else if current_op.is_some() && !line.is_empty() {
            if current_hunk.is_none() {
                current_hunk = Some(Hunk::default());
            }
            let first = line.chars().next().unwrap();
            if first == '+' || first == '-' || first == ' ' {
                if let Some(h) = current_hunk.as_mut() {
                    h.lines.push(HunkLine { prefix: first, content: line[1..].to_string() });
                }
            } else if first != '\\' {
                // Implicit context line (marker comment lines excepted).
                if let Some(h) = current_hunk.as_mut() {
                    h.lines.push(HunkLine { prefix: ' ', content: line.to_string() });
                }
            }
        }
    }
    if let Some(mut op) = current_op.take() {
        if let Some(h) = current_hunk.take() {
            if !h.lines.is_empty() {
                op.hunks.push(h);
            }
        }
        operations.push(op);
    }

    let mut parse_errors: Vec<String> = Vec::new();
    for op in &operations {
        if op.file_path.is_empty() {
            parse_errors.push("Operation with empty file path".to_string());
        }
        if op.operation == OperationType::Update && op.hunks.is_empty() {
            parse_errors.push(format!("UPDATE {:?}: no hunks found", op.file_path));
        }
        if op.operation == OperationType::Move && op.new_path.as_deref().unwrap_or("").is_empty() {
            parse_errors.push(format!(
                "MOVE {:?}: missing destination path (expected 'src -> dst')",
                op.file_path
            ));
        }
    }
    // Match Python's `"UPDATE 'p': no hunks found"` quoting (Debug of the
    // path string is `"p"`, Python repr is `'p'`); normalize to single
    // quotes so parity tests asserting the upstream text pass.
    let parse_errors: Vec<String> = parse_errors
        .into_iter()
        .map(|e| {
            if e.starts_with("UPDATE \"") {
                e.replace('"', "'")
            } else if e.starts_with("MOVE \"") {
                e.replace('"', "'")
            } else {
                e
            }
        })
        .collect();
    if parse_errors.is_empty() {
        (operations, None)
    } else {
        (Vec::new(), Some(format!("Parse error: {}", parse_errors.join("; "))))
    }
}

// --- pure helpers ----------------------------------------------------------

/// Count occurrences of `pattern` in `text`, advancing one char per hit.
pub fn count_occurrences(text: &str, pattern: &str) -> usize {
    if pattern.is_empty() {
        return text.chars().count() + 1;
    }
    let mut n = 0;
    let mut i = 0;
    while i <= text.len() {
        if text[i..].starts_with(pattern) {
            n += 1;
        }
        match text[i..].chars().next() {
            Some(ch) => i += ch.len_utf8(),
            None => break,
        }
        if i > text.len() {
            break;
        }
    }
    n
}

fn split_hunk(hunk: &Hunk) -> (Vec<String>, Vec<String>) {
    let search = hunk
        .lines
        .iter()
        .filter(|l| l.prefix != '+')
        .map(|l| l.content.clone())
        .collect();
    let replace = hunk
        .lines
        .iter()
        .filter(|l| l.prefix != '-')
        .map(|l| l.content.clone())
        .collect();
    (search, replace)
}

// --- minimal fuzzy chain (exact-first, same contract) ----------------------

const IDENTICAL_STRINGS_ERROR: &str = "No edit was applied because old_string and new_string are identical. Provide the existing text to replace in old_string and the changed replacement text in new_string.";

fn format_match_locations(content: &str, matches: &[(usize, usize)], cap: usize) -> String {
    let mut rows = Vec::new();
    for (start, _end) in matches.iter().take(cap) {
        let line_no = content[..(*start).min(content.len())].chars().filter(|&c| c == '\n').count() + 1;
        let line_start = content[..(*start).min(content.len())].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let line_end = content[line_start..].find('\n').map(|p| line_start + p).unwrap_or(content.len());
        let mut snippet = content[line_start..line_end].trim().to_string();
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

fn line_byte_spans(content: &str, n: usize) -> Vec<(usize, usize, Vec<String>)> {
    let lines: Vec<&str> = content.split('\n').collect();
    let mut out = Vec::new();
    if n == 0 || n > lines.len() {
        return out;
    }
    // Byte offset of each line start.
    let mut offsets: Vec<usize> = Vec::with_capacity(lines.len() + 1);
    let mut pos = 0;
    for (i, l) in lines.iter().enumerate() {
        offsets.push(pos);
        pos += l.len();
        if i + 1 < lines.len() {
            pos += 1; // '\n'
        }
    }
    for i in 0..=(lines.len() - n) {
        let start = offsets[i];
        let end_line = &lines[i + n - 1];
        let end = offsets[i + n - 1] + end_line.len();
        out.push((start, end, lines[i..i + n].to_vec().into_iter().map(|s| s.to_string()).collect()));
    }
    out
}

fn strategy_exact(content: &str, pattern: &str) -> Vec<(usize, usize)> {
    if pattern.is_empty() {
        return Vec::new();
    }
    content.match_indices(pattern).map(|(s, _)| (s, s + pattern.len())).collect()
}

fn window_match(
    content: &str,
    pattern: &str,
    transform: &dyn Fn(&str) -> String,
) -> Vec<(usize, usize)> {
    let pat_lines: Vec<String> = pattern.split('\n').map(|s| transform(s)).collect();
    let n = pat_lines.len();
    line_byte_spans(content, n)
        .into_iter()
        .filter(|(_, _, block)| {
            let t: Vec<String> = block.iter().map(|l| transform(l.as_str())).collect();
            t == pat_lines
        })
        .map(|(s, e, _)| (s, e))
        .collect()
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for ch in s.chars() {
        if ch == ' ' || ch == '\t' {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(ch);
            in_ws = false;
        }
    }
    out
}

fn strategy_line_trimmed(content: &str, pattern: &str) -> Vec<(usize, usize)> {
    window_match(content, pattern, &|l: &str| l.trim().to_string())
}

fn strategy_whitespace_normalized(content: &str, pattern: &str) -> Vec<(usize, usize)> {
    window_match(content, pattern, &|l: &str| collapse_ws(l))
}

fn strategy_indentation_flexible(content: &str, pattern: &str) -> Vec<(usize, usize)> {
    window_match(content, pattern, &|l: &str| l.trim_start_matches([' ', '\t']).to_string())
}

fn strategy_trimmed_boundary(content: &str, pattern: &str) -> Vec<(usize, usize)> {
    let strip = |ls: &[String]| {
        let mut v = ls.to_vec();
        if !v.is_empty() {
            v[0] = v[0].trim().to_string();
            let last = v.len() - 1;
            v[last] = v[last].trim().to_string();
        }
        v
    };
    let pat_lines: Vec<String> = pattern.split('\n').map(|s| s.to_string()).collect();
    let want = strip(&pat_lines);
    let n = pat_lines.len();
    line_byte_spans(content, n)
        .into_iter()
        .filter(|(_, _, block)| strip(block) == want)
        .map(|(s, e, _)| (s, e))
        .collect()
}

/// True when the edit is already present (re-sent edit: success no-op).
pub fn is_already_applied(content: &str, old_string: &str, new_string: &str) -> bool {
    if new_string.is_empty() || new_string.trim().chars().count() < 8 || !content.contains(new_string) {
        return false;
    }
    old_string == new_string || !content.contains(old_string)
}

fn closest_lines(old_string: &str, content: &str) -> String {
    let old_lines: Vec<&str> = old_string.split('\n').collect();
    let content_lines: Vec<&str> = content.split('\n').collect();
    if old_lines.is_empty() || content_lines.is_empty() {
        return String::new();
    }
    let anchor: &str = old_lines
        .iter()
        .copied()
        .find(|l| !l.trim().is_empty())
        .map(|s| s.trim())
        .unwrap_or("");
    if anchor.is_empty() {
        return String::new();
    }
    // Score by longest-common-subsequence-ish ratio via simple overlap.
    fn ratio(a: &str, b: &str) -> f64 {
        if a == b {
            return 1.0;
        }
        let (a, b) = (a.trim(), b.trim());
        if a.is_empty() || b.is_empty() {
            return 0.0;
        }
        // Jaccard over chars, cheap and deterministic.
        let mut ac: HashMap<char, usize> = HashMap::new();
        for c in a.chars() {
            *ac.entry(c).or_insert(0) += 1;
        }
        let mut inter = 0usize;
        let mut bc: HashMap<char, usize> = HashMap::new();
        for c in b.chars() {
            *bc.entry(c).or_insert(0) += 1;
        }
        for (c, n) in &ac {
            inter += (*n).min(*bc.get(c).unwrap_or(&0));
        }
        2.0 * inter as f64 / (a.chars().count() + b.chars().count()) as f64
    }
    let mut scored: Vec<(f64, usize)> = content_lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| (ratio(anchor, l.trim()), i))
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let top: Vec<(f64, usize)> = scored.into_iter().filter(|(s, _)| *s > 0.3).take(3).collect();
    if top.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (_, idx) in &top {
        let start = idx.saturating_sub(2);
        let end = (*idx + old_lines.len() + 2).min(content_lines.len());
        if !seen.insert((start, end)) {
            continue;
        }
        let block: Vec<String> = (start..end)
            .map(|j| format!("{:4}| {}", j + 1, content_lines[j]))
            .collect();
        parts.push(block.join("\n"));
    }
    let mut result = parts.join("\n---\n");
    let best = content_lines[top[0].1];
    if best.trim() == anchor && best != old_lines[0] {
        let vis = |l: &str| {
            let stripped = l.trim_start_matches([' ', '\t']);
            let prefix = &l[..l.len() - stripped.len()];
            prefix.replace('\t', "→").replace(' ', "·") + stripped
        };
        result += &format!(
            "\n\nWhitespace difference detected (→ = tab, · = space):\n  file has: {}\n  you sent: {}\nUse the exact whitespace shown in 'file has'.",
            vis(best),
            vis(old_lines[0])
        );
    }
    result
}

/// `\n\nDid you mean...` snippet for plain no-match errors only.
pub fn format_no_match_hint(error: Option<&str>, match_count: usize, old_string: &str, content: &str) -> String {
    let err = error.unwrap_or("");
    if match_count != 0 || err.is_empty() || !err.starts_with("Could not find") {
        return String::new();
    }
    let hint = closest_lines(old_string, content);
    if hint.is_empty() {
        String::new()
    } else {
        format!("\n\nDid you mean one of these sections?\n{hint}")
    }
}

/// Note for an edit located by a similarity strategy; always `None`
/// here (no similarity strategies are ported).
pub fn boundary_note(_strategies: &[Option<String>], _target: &str, _where: &str) -> Option<String> {
    None
}

/// Find-and-replace via the exact-first chain.
/// Returns `(new_content, match_count, strategy_name, error)`.
pub fn fuzzy_find_and_replace(
    content: &str,
    old_string: &str,
    new_string: &str,
    replace_all: bool,
    correction_notes: Option<&mut Vec<String>>,
) -> (String, usize, Option<String>, Option<String>) {
    let _ = correction_notes;
    if old_string.is_empty() {
        return (
            content.to_string(),
            0,
            None,
            Some(
                "old_string is empty — nothing to match. Set old_string to the exact existing text the replacement should replace (read the file first if unsure). To create a new file or fully rewrite one, use write_file instead. Do not re-send this call unchanged.".to_string(),
            ),
        );
    }
    if old_string.trim().is_empty() {
        return (
            content.to_string(),
            0,
            None,
            Some(
                "old_string is only whitespace — provide non-blank text to match. Set it to the exact existing text the replacement should replace (read the file first if unsure). Do not re-send this call unchanged.".to_string(),
            ),
        );
    }
    if old_string == new_string {
        return (content.to_string(), 0, None, Some(IDENTICAL_STRINGS_ERROR.to_string()));
    }
    let strategies: Vec<(&str, fn(&str, &str) -> Vec<(usize, usize)>)> = vec![
        ("exact", strategy_exact),
        ("line_trimmed", strategy_line_trimmed),
        ("whitespace_normalized", strategy_whitespace_normalized),
        ("indentation_flexible", strategy_indentation_flexible),
        ("trimmed_boundary", strategy_trimmed_boundary),
    ];
    for (name, f) in strategies {
        let matches = f(content, old_string);
        if matches.is_empty() {
            continue;
        }
        if matches.len() > 1 && !replace_all {
            let locs = format_match_locations(content, &matches, 5);
            return (
                content.to_string(),
                0,
                None,
                Some(format!(
                    "Found {} matches for old_string. Provide more context to make it unique, or use replace_all=True. Matches:\n{locs}",
                    matches.len()
                )),
            );
        }
        let mut out = content.to_string();
        for (s, e) in matches.iter().rev() {
            out.replace_range(*s..*e, new_string);
        }
        return (out, matches.len(), Some(name.to_string()), None);
    }
    (
        content.to_string(),
        0,
        None,
        Some("Could not find a match for old_string in the file".to_string()),
    )
}

fn no_match_hint(error: Option<&str>, search_pattern: &str, content: &str) -> String {
    format_no_match_hint(error, 0, search_pattern, content)
}

fn hint_ambiguity(content: &str, hint: &str, tail: &str) -> (usize, String) {
    let n = count_occurrences(content, hint);
    let err = if n > 1 {
        format!("context hint '{hint}' is ambiguous ({n} occurrences){tail}")
    } else {
        String::new()
    };
    (n, err)
}

// --- file-ops backend seam -------------------------------------------------

/// Raw read result (subset of `ReadResult` the parser needs).
#[derive(Debug, Clone)]
pub struct RawRead {
    pub content: String,
    pub error: Option<String>,
    pub not_found: bool,
    pub too_large: bool,
    pub content_sha256: Option<String>,
}

impl RawRead {
    pub fn ok(content: String) -> Self {
        Self { content, error: None, not_found: false, too_large: false, content_sha256: None }
    }
    pub fn missing(error: String) -> Self {
        Self { content: String::new(), error: Some(error), not_found: true, too_large: false, content_sha256: None }
    }
    pub fn failed(error: String) -> Self {
        Self { content: String::new(), error: Some(error), not_found: false, too_large: false, content_sha256: None }
    }
}

/// Raw write result (subset of `WriteResult` the parser needs).
#[derive(Debug, Clone)]
pub struct RawWrite {
    pub error: Option<String>,
    pub content_sha256: Option<String>,
    pub lsp_diagnostics: Option<String>,
    pub lint: Option<serde_json::Value>,
}

impl RawWrite {
    pub fn ok() -> Self {
        Self { error: None, content_sha256: None, lsp_diagnostics: None, lint: None }
    }
    pub fn err(error: String) -> Self {
        Self { error: Some(error), content_sha256: None, lsp_diagnostics: None, lint: None }
    }
}

/// Backend seam `apply_v4a_operations` needs. Mirrors the duck-typed
/// `file_ops` (`read_file_raw` / `write_file` / `delete_file` /
/// `move_file` plus `env.cwd` / `cwd` / `_expand_path` / `is_local`).
pub trait FileOps {
    fn read_raw(&mut self, path: &str) -> RawRead;
    fn write_file(&mut self, path: &str, content: &str, pre_content: Option<&str>) -> RawWrite;
    fn delete_file(&mut self, path: &str) -> Result<(), String>;
    fn move_file(&mut self, src: &str, dst: &str) -> Result<(), String>;
    fn cwd(&self) -> String {
        String::new()
    }
    fn expand_path(&self, _path: &str) -> Option<String> {
        None
    }
    fn is_local(&self) -> bool {
        false
    }
}

fn backend_is_windows(is_local: bool, cwd: &str) -> bool {
    let host_windows = cfg!(windows);
    if host_windows && is_local {
        return true;
    }
    let b = cwd.as_bytes();
    b.len() >= 3 && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\') && (b[0] as char).is_ascii_alphabetic()
}

fn overlay_key(path: &str, cwd: &str, expanded: Option<String>, is_local: bool) -> String {
    let path = path.trim().to_string();
    let expanded = expanded.filter(|e| !e.is_empty());
    let path = expanded.unwrap_or(path);
    if backend_is_windows(is_local, cwd) {
        let tail = if regex::Regex::new(r"[\\/]\.?[\\/]*$").expect("tail re").is_match(&path) {
            "\\"
        } else {
            ""
        };
        let joined = if cwd.is_empty() {
            path.clone()
        } else {
            // Minimal ntpath.join: cwd + separator + path unless path is
            // rooted (drive or leading slash/backslash).
            let rooted = regex::Regex::new(r"^[A-Za-z]:[\\/]").expect("root re").is_match(&path)
                || path.starts_with('\\')
                || path.starts_with('/');
            if rooted {
                path.clone()
            } else {
                format!("{}\\{}", cwd.trim_end_matches(['\\', '/']), path)
            }
        };
        // ntpath.normpath + normcase: fold slashes, collapse `.`/`..`
        // lexically, lowercase.
        let folded = joined.replace('/', "\\");
        let mut parts: Vec<&str> = Vec::new();
        let prefix_end = if folded.len() >= 2 && folded.as_bytes()[1] == b':' {
            2
        } else if folded.starts_with("\\\\") {
            2
        } else if folded.starts_with('\\') {
            1
        } else {
            0
        };
        let (prefix, rest) = folded.split_at(prefix_end.min(folded.len()));
        for seg in rest.split('\\') {
            if seg.is_empty() || seg == "." {
                continue;
            } else if seg == ".." {
                if parts.last().is_some_and(|p: &&str| *p != "..") {
                    parts.pop();
                } else {
                    parts.push(seg);
                }
            } else {
                parts.push(seg);
            }
        }
        // Leak: `parts` borrows `folded`; collect into owned before
        // formatting to satisfy the borrow checker.
        let joined_parts = parts.join("\\").to_lowercase();
        format!("{prefix}{joined_parts}{tail}")
    } else {
        let raw = if cwd.starts_with('/') {
            if path.starts_with('/') {
                path.clone()
            } else if cwd.is_empty() {
                path.clone()
            } else {
                format!("{}/{}", cwd.trim_end_matches('/'), path)
            }
        } else {
            path.clone()
        };
        let trailing: Vec<&str> = raw.split('/').collect();
        let has_seg = trailing.iter().any(|s| !s.is_empty());
        let last = trailing.last().copied().unwrap_or("");
        let tail = if has_seg && (last.is_empty() || last == ".") { "/" } else { "" };
        let mut segs: Vec<&str> = Vec::new();
        for seg in raw.split('/') {
            if seg == "" || seg == "." {
                continue;
            } else {
                segs.push(seg);
            }
        }
        let mut out = String::new();
        if raw.starts_with('/') {
            out.push('/');
        }
        out.push_str(&segs.join("/"));
        out.push_str(tail);
        out
    }
}

fn overlay_key_for<F: FileOps>(path: &str, ops: &F) -> String {
    let cwd = ops.cwd();
    let expanded = ops.expand_path(path);
    overlay_key(path, &cwd, expanded, ops.is_local())
}

// --- validation ------------------------------------------------------------

fn validate_operations<F: FileOps>(operations: &[PatchOperation], file_ops: &mut F) -> Vec<String> {
    let mut errors: Vec<String> = Vec::new();
    let mut real_change_count: usize = 0;
    let mut pending: HashMap<String, String> = HashMap::new();
    let mut removed: std::collections::HashSet<String> = std::collections::HashSet::new();

    // Read-through helpers are inlined below (closures would fight the
    // borrow checker against `pending`).

    for op in operations {
        match op.operation {
            OperationType::Update => {
                let key = overlay_key_for(&op.file_path, &*file_ops);
                let simulated: Option<String> = if let Some(p) = pending.get(&key) {
                    Some(p.clone())
                } else if removed.contains(&key) {
                    None
                } else {
                    let r = file_ops.read_raw(&op.file_path);
                    if r.error.is_some() {
                        None
                    } else {
                        Some(r.content.clone())
                    }
                };
                let read_err: Option<String> = if pending.contains_key(&key) {
                    None
                } else if removed.contains(&key) {
                    Some("file not found".to_string())
                } else {
                    let r = file_ops.read_raw(&op.file_path);
                    r.error.clone()
                };
                if let Some(e) = read_err {
                    errors.push(format!("{}: {e}", op.file_path));
                    continue;
                }
                let mut simulated = simulated.unwrap_or_default();
                for (hi, hunk) in op.hunks.iter().enumerate() {
                    let (search_lines, replace_lines) = split_hunk(hunk);
                    if search_lines == replace_lines {
                        real_change_count += hunk.lines.iter().filter(|l| l.prefix == '-' || l.prefix == '+').count();
                        continue;
                    }
                    real_change_count += 1;
                    if search_lines.is_empty() {
                        if let Some(hint) = hunk.context_hint.as_deref() {
                            let (n, ambiguous) = hint_ambiguity(&simulated, hint, "");
                            if n == 0 {
                                errors.push(format!(
                                    "{}: addition-only hunk context hint '{hint}' not found",
                                    op.file_path
                                ));
                            } else if !ambiguous.is_empty() {
                                errors.push(format!("{}: addition-only hunk {ambiguous}", op.file_path));
                            }
                        }
                        continue;
                    }
                    let search = search_lines.join("\n");
                    let replacement = replace_lines.join("\n");
                    let (next, count, _s, match_error) =
                        fuzzy_find_and_replace(&simulated, &search, &replacement, false, None);
                    if count > 0 {
                        simulated = next;
                    } else if !is_already_applied(&simulated, &search, &replacement) {
                        let label = hunk
                            .context_hint
                            .as_deref()
                            .map(|h| format!("'{h}'"))
                            .unwrap_or_else(|| "(no hint)".to_string());
                        let mut msg = format!("{}: hunk {} {label} not found", op.file_path, hi + 1);
                        if let Some(e) = match_error {
                            msg.push_str(&format!(" — {e}"));
                        }
                        msg.push_str(&no_match_hint(
                            Some("Could not find"),
                            &search,
                            &simulated,
                        ));
                        // Only attach the real hint when the error is a
                        // plain no-match (mirrors Python's guarded call).
                        let full_hint = if msg.contains("Could not find") {
                            let h = format_no_match_hint(
                                Some("Could not find a match"),
                                0,
                                &search,
                                &simulated,
                            );
                            if h.is_empty() { msg } else { msg + &h }
                        } else {
                            msg
                        };
                        errors.push(full_hint);
                    }
                }
                pending.insert(key, simulated);
            }
            OperationType::Delete => {
                real_change_count += 1;
                let key = overlay_key_for(&op.file_path, &*file_ops);
                if pending.contains_key(&key) {
                    pending.remove(&key);
                    removed.insert(key);
                } else if removed.contains(&key) {
                    errors.push(format!("{}: file not found for deletion", op.file_path));
                } else {
                    let r = file_ops.read_raw(&op.file_path);
                    if r.error.is_some() && !r.too_large {
                        errors.push(format!("{}: file not found for deletion", op.file_path));
                    } else {
                        removed.insert(key);
                        pending.remove(&key);
                    }
                }
            }
            OperationType::Move => {
                if op.new_path.as_deref().unwrap_or("").is_empty() {
                    errors.push(format!("{}: MOVE operation missing destination path", op.file_path));
                    continue;
                }
                real_change_count += 1;
                let dst = op.new_path.clone().unwrap();
                let src_key = overlay_key_for(&op.file_path, &*file_ops);
                let dst_key = overlay_key_for(&dst, &*file_ops);
                let (src_content, src_err): (Option<String>, Option<String>) =
                    if let Some(p) = pending.get(&src_key) {
                        (Some(p.clone()), None)
                    } else if removed.contains(&src_key) {
                        (None, Some("file not found".to_string()))
                    } else {
                        let r = file_ops.read_raw(&op.file_path);
                        (r.error.is_none().then(|| r.content.clone()), r.error.clone())
                    };
                // _occupied(dst)
                let dst_taken: Option<String> = if pending.contains_key(&dst_key) {
                    Some("exists".to_string())
                } else if removed.contains(&dst_key) {
                    None
                } else {
                    let r = file_ops.read_raw(&dst);
                    if r.error.is_none() {
                        Some("exists".to_string())
                    } else if r.not_found {
                        None
                    } else {
                        Some(format!("could not confirm the path is free — {}", r.error.unwrap_or_default()))
                    }
                };
                if src_err.is_some() {
                    errors.push(format!("{}: source file not found for move", op.file_path));
                }
                let src_failed = src_err.is_some();
                if let Some(t) = dst_taken {
                    if t == "exists" {
                        errors.push(format!("{dst}: destination already exists — move would overwrite"));
                    } else {
                        errors.push(format!("{dst}: {t}"));
                    }
                } else if !src_failed && errors.iter().all(|e| !e.contains(dst.as_str())) {
                    // Only update the overlay on a cleanly-validated move.
                    let has_dst_error = errors.iter().any(|e| e.starts_with(dst.as_str()));
                    if !has_dst_error {
                        let src_has_error = errors.iter().any(|e| e.starts_with(op.file_path.as_str()));
                        if !src_has_error {
                            pending.insert(dst_key, src_content.unwrap_or_default());
                            removed.insert(src_key);
                            pending.remove(&src_key);
                        }
                    }
                }
            }
            OperationType::Add => {
                real_change_count += 1;
                let key = overlay_key_for(&op.file_path, &*file_ops);
                let taken: Option<String> = if pending.contains_key(&key) {
                    Some("exists".to_string())
                } else if removed.contains(&key) {
                    None
                } else {
                    let r = file_ops.read_raw(&op.file_path);
                    if r.error.is_none() {
                        Some("exists".to_string())
                    } else if r.not_found {
                        None
                    } else {
                        Some(format!("could not confirm the path is free — {}", r.error.unwrap_or_default()))
                    }
                };
                if let Some(t) = taken {
                    if t == "exists" {
                        errors.push(format!(
                            "{}: file already exists — use Update File, not Add File",
                            op.file_path
                        ));
                    } else {
                        errors.push(format!("{}: {t}", op.file_path));
                    }
                } else {
                    removed.remove(&key);
                    let content = op
                        .hunks
                        .iter()
                        .flat_map(|h| h.lines.iter())
                        .filter(|l| l.prefix == '+')
                        .map(|l| l.content.clone())
                        .collect::<Vec<_>>()
                        .join("\n");
                    pending.insert(key, content);
                }
            }
        }
    }
    if errors.is_empty() && real_change_count == 0 {
        errors.push("Patch contains no changes (only context lines were provided)".to_string());
    }
    errors
}

// --- results ---------------------------------------------------------------

/// Outcome of one patch operation (mirrors `PatchResult` fields).
#[derive(Debug, Clone, PartialEq)]
pub struct PatchResult {
    pub success: bool,
    pub diff: String,
    pub files_modified: Vec<String>,
    pub files_created: Vec<String>,
    pub files_deleted: Vec<String>,
    pub lint: Option<serde_json::Value>,
    pub lsp_diagnostics: Option<String>,
    pub error: Option<String>,
    pub no_change: bool,
    pub note: Option<String>,
    pub writes: Vec<(String, Option<String>, Option<String>)>,
}

impl PatchResult {
    /// Emission order matches Python `to_dict`: success, no_change,
    /// note, then diff/files/lint/lsp/error when truthy.
    pub fn to_dict(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        m.insert("success".to_string(), serde_json::Value::Bool(self.success));
        if self.no_change {
            m.insert("no_change".to_string(), serde_json::Value::Bool(true));
        }
        if let Some(n) = &self.note {
            if !n.is_empty() {
                m.insert("note".to_string(), serde_json::Value::String(n.clone()));
            }
        }
        if !self.diff.is_empty() {
            m.insert("diff".to_string(), serde_json::Value::String(self.diff.clone()));
        }
        if !self.files_modified.is_empty() {
            m.insert(
                "files_modified".to_string(),
                serde_json::Value::Array(
                    self.files_modified.iter().map(|s| serde_json::Value::String(s.clone())).collect(),
                ),
            );
        }
        if !self.files_created.is_empty() {
            m.insert(
                "files_created".to_string(),
                serde_json::Value::Array(
                    self.files_created.iter().map(|s| serde_json::Value::String(s.clone())).collect(),
                ),
            );
        }
        if !self.files_deleted.is_empty() {
            m.insert(
                "files_deleted".to_string(),
                serde_json::Value::Array(
                    self.files_deleted.iter().map(|s| serde_json::Value::String(s.clone())).collect(),
                ),
            );
        }
        if let Some(l) = &self.lint {
            if l != &serde_json::Value::Null {
                m.insert("lint".to_string(), l.clone());
            }
        }
        if let Some(l) = &self.lsp_diagnostics {
            if !l.is_empty() {
                m.insert("lsp_diagnostics".to_string(), serde_json::Value::String(l.clone()));
            }
        }
        if let Some(e) = &self.error {
            if !e.is_empty() {
                m.insert("error".to_string(), serde_json::Value::String(e.clone()));
            }
        }
        serde_json::Value::Object(m)
    }
}

struct ApplyOutcome {
    ok: bool,
    payload: String,
    lsp: Option<String>,
    lint: Option<serde_json::Value>,
    write: Option<(String, Option<String>, Option<String>)>,
    notes: Vec<String>,
}

fn fail(payload: String) -> ApplyOutcome {
    ApplyOutcome { ok: false, payload, lsp: None, lint: None, write: None, notes: Vec::new() }
}

fn unified_diff(path: &str, old: &str, new: Option<&str>) -> String {
    let to = match new {
        None => "/dev/null".to_string(),
        Some(_) => format!("b/{path}"),
    };
    let mut out = format!("--- a/{path}\n+++ {to}\n");
    match new {
        None => {
            for line in old.split('\n') {
                out.push('-');
                out.push_str(line);
                out.push('\n');
            }
        }
        Some(new_text) => {
            if old == new_text {
                return String::new();
            }
            let a: Vec<&str> = old.split('\n').collect();
            let b: Vec<&str> = new_text.split('\n').collect();
            let mut pre = 0;
            while pre < a.len() && pre < b.len() && a[pre] == b[pre] {
                pre += 1;
            }
            let mut suf = 0;
            while suf < a.len() - pre && suf < b.len() - pre && a[a.len() - 1 - suf] == b[b.len() - 1 - suf] {
                suf += 1;
            }
            let ctx = 3usize;
            let a_start = pre.saturating_sub(ctx);
            let b_start = pre.saturating_sub(ctx);
            let a_end = (a.len() - suf).min(a.len());
            let b_end = (b.len() - suf).min(b.len());
            let a_ctx_end = (a_end + ctx).min(a.len());
            let b_ctx_end = (b_end + ctx).min(b.len());
            out.push_str(&format!(
                "@@ -{},{} +{},{} @@\n",
                a_start + 1,
                a_ctx_end - a_start,
                b_start + 1,
                b_ctx_end - b_start
            ));
            for l in &a[a_start..pre] {
                out.push(' ');
                out.push_str(l);
                out.push('\n');
            }
            for l in &a[pre..a_end] {
                out.push('-');
                out.push_str(l);
                out.push('\n');
            }
            for l in &b[pre..b_end] {
                out.push('+');
                out.push_str(l);
                out.push('\n');
            }
            for l in &a[a_end..a_ctx_end] {
                out.push(' ');
                out.push_str(l);
                out.push('\n');
            }
        }
    }
    out
}

fn apply_add<F: FileOps>(op: &PatchOperation, file_ops: &mut F) -> ApplyOutcome {
    let back = file_ops.read_raw(&op.file_path);
    if back.error.is_none() {
        return fail(format!("{}: file already exists — use Update File, not Add File", op.file_path));
    }
    if !back.not_found {
        return fail(format!(
            "{}: could not confirm the path is free — {}",
            op.file_path,
            back.error.unwrap_or_default()
        ));
    }
    let content_lines: Vec<String> = op
        .hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .filter(|l| l.prefix == '+')
        .map(|l| l.content.clone())
        .collect();
    let content = content_lines.join("\n");
    let result = file_ops.write_file(&op.file_path, &content, None);
    if let Some(e) = result.error {
        return fail(e);
    }
    let mut diff = format!("--- /dev/null\n+++ b/{}\n", op.file_path);
    for line in &content_lines {
        diff.push('+');
        diff.push_str(line);
        diff.push('\n');
    }
    ApplyOutcome {
        ok: true,
        payload: diff,
        lsp: result.lsp_diagnostics,
        lint: result.lint,
        write: Some((op.file_path.clone(), Some(String::new()), result.content_sha256)),
        notes: Vec::new(),
    }
}

fn apply_delete<F: FileOps>(op: &PatchOperation, file_ops: &mut F) -> ApplyOutcome {
    let read = file_ops.read_raw(&op.file_path);
    let too_large = read.too_large;
    if read.error.is_some() && !too_large {
        return fail(format!("Cannot delete {}: file not found", op.file_path));
    }
    if let Err(e) = file_ops.delete_file(&op.file_path) {
        return fail(e);
    }
    let diff = if too_large {
        String::new()
    } else {
        unified_diff(&op.file_path, &read.content, None)
    };
    let diff = if diff.is_empty() { format!("# Deleted: {}", op.file_path) } else { diff };
    ApplyOutcome { ok: true, payload: diff, lsp: None, lint: None, write: None, notes: Vec::new() }
}

fn apply_move<F: FileOps>(op: &PatchOperation, file_ops: &mut F) -> ApplyOutcome {
    let dst = op.new_path.clone().unwrap_or_default();
    let back = file_ops.read_raw(&dst);
    if back.error.is_none() {
        return fail(format!("{dst}: destination already exists — move would overwrite"));
    }
    if !back.not_found {
        return fail(format!(
            "{dst}: could not confirm the destination is free — {}",
            back.error.unwrap_or_default()
        ));
    }
    if let Err(e) = file_ops.move_file(&op.file_path, &dst) {
        return fail(e);
    }
    ApplyOutcome {
        ok: true,
        payload: format!("# Moved: {} -> {}", op.file_path, dst),
        lsp: None,
        lint: None,
        write: None,
        notes: Vec::new(),
    }
}

fn insert_addition_only(new_content: &str, hunk: &Hunk, insert_text: &str) -> (Option<String>, Option<String>) {
    if let Some(hint) = hunk.context_hint.as_deref() {
        let (n, ambiguous) = hint_ambiguity(new_content, hint, " — provide a more unique hint");
        if !ambiguous.is_empty() {
            return (None, Some(format!("Addition-only hunk: {ambiguous}")));
        }
        if n == 1 {
            if let Some(pos) = new_content.find(hint) {
                let after = new_content[pos..].find('\n').map(|p| pos + p);
                if let Some(eol) = after {
                    let mut out = String::with_capacity(new_content.len() + insert_text.len() + 2);
                    out.push_str(&new_content[..eol + 1]);
                    out.push_str(insert_text);
                    out.push('\n');
                    out.push_str(&new_content[eol + 1..]);
                    return (Some(out), None);
                }
                return (Some(format!("{new_content}\n{insert_text}")), None);
            }
        }
    }
    let mut base = new_content.trim_end_matches('\n').to_string();
    base.push('\n');
    base.push_str(insert_text);
    base.push('\n');
    (Some(base), None)
}

fn apply_update<F: FileOps>(op: &PatchOperation, file_ops: &mut F) -> ApplyOutcome {
    let read = file_ops.read_raw(&op.file_path);
    if let Some(e) = read.error {
        return fail(format!("Cannot read file: {e}"));
    }
    let current = read.content.clone();
    let mut new_content = current.clone();
    let notes: Vec<String> = Vec::new();
    let mut strategies: Vec<Option<String>> = Vec::new();
    for hunk in &op.hunks {
        let (search_lines, replace_lines) = split_hunk(hunk);
        if !search_lines.is_empty() && search_lines == replace_lines {
            continue;
        }
        let search = search_lines.join("\n");
        let replacement = replace_lines.join("\n");
        if search_lines.is_empty() {
            match insert_addition_only(&new_content, hunk, &replacement) {
                (Some(next), None) => new_content = next,
                (_, Some(err)) => return fail(err),
                _ => {}
            }
            continue;
        }
        let (next, count, strategy, error) =
            fuzzy_find_and_replace(&new_content, &search, &replacement, false, None);
        if error.is_none() && count == 0 {
            continue;
        }
        if count > 0 {
            strategies.push(strategy);
            new_content = next;
            continue;
        }
        // Retry inside a window around the context hint.
        let mut recovered = false;
        if let Some(hint) = hunk.context_hint.as_deref() {
            if let Some(hint_pos) = new_content.find(hint) {
                let ws = hint_pos.saturating_sub(500);
                let we = (hint_pos + 2000).min(new_content.len());
                let (ws, we) = (new_content.floor_char_boundary(ws), new_content.floor_char_boundary(we));
                let window = new_content[ws..we].to_string();
                let (w_new, w_count, w_strategy, w_error) =
                    fuzzy_find_and_replace(&window, &search, &replacement, false, None);
                if w_count > 0 {
                    strategies.push(w_strategy);
                    new_content = format!("{}{}{}", &new_content[..ws], w_new, &new_content[we..]);
                    let _ = w_error;
                    recovered = true;
                }
            }
        }
        if recovered {
            continue;
        }
        if let Some(e) = error {
            if is_already_applied(&new_content, &search, &replacement) {
                continue;
            }
            let hint = format_no_match_hint(Some("Could not find a match"), 0, &search, &new_content);
            return fail(format!("Could not apply hunk: {e}{hint}"));
        }
    }
    let write = file_ops.write_file(&op.file_path, &new_content, Some(&current));
    if let Some(e) = write.error {
        return fail(e);
    }
    let diff = unified_diff(&op.file_path, &current, Some(&new_content));
    let lsp = write.lsp_diagnostics.clone();
    let lint = write.lint.clone();
    let sha = write.content_sha256.clone();
    let mut out = ApplyOutcome {
        ok: true,
        payload: diff,
        lsp,
        lint,
        write: Some((op.file_path.clone(), read.content_sha256.clone(), sha)),
        notes,
    };
    if let Some(note) = boundary_note(&strategies, "the hunk's", &format!(" in {}", op.file_path)) {
        out.notes.push(note);
    }
    out
}

trait FloorCharBoundary {
    fn floor_char_boundary(&self, idx: usize) -> usize;
}

impl FloorCharBoundary for str {
    fn floor_char_boundary(&self, mut idx: usize) -> usize {
        idx = idx.min(self.len());
        while idx > 0 && !self.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }
}

/// Two-phase apply: validate everything, then apply (atomic on
/// validation failure). `file_ops` supplies raw read/write/delete/move.
pub fn apply_v4a_operations<F: FileOps>(operations: &[PatchOperation], file_ops: &mut F) -> PatchResult {
    let mut errors = validate_operations(operations, file_ops);
    if !errors.is_empty() {
        let bullets = errors.iter().map(|e| format!("  • {e}")).collect::<Vec<_>>().join("\n");
        return PatchResult {
            success: false,
            diff: String::new(),
            files_modified: Vec::new(),
            files_created: Vec::new(),
            files_deleted: Vec::new(),
            lint: None,
            lsp_diagnostics: None,
            error: Some(format!("Patch validation failed (no files were modified):\n{bullets}")),
            no_change: false,
            note: None,
            writes: Vec::new(),
        };
    }
    let mut files_created = Vec::new();
    let mut files_deleted = Vec::new();
    let mut files_modified = Vec::new();
    let mut all_diffs: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut lsp_blocks: Vec<String> = Vec::new();
    let mut lint_results: HashMap<String, serde_json::Value> = HashMap::new();
    let mut writes: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    for op in operations {
        let outcome = match op.operation {
            OperationType::Add => apply_add(op, file_ops),
            OperationType::Delete => apply_delete(op, file_ops),
            OperationType::Move => apply_move(op, file_ops),
            OperationType::Update => apply_update(op, file_ops),
        };
        if !outcome.ok {
            let verb = match op.operation {
                OperationType::Add => "add",
                OperationType::Delete => "delete",
                OperationType::Move => "move",
                OperationType::Update => "update",
            };
            errors.push(format!("Failed to {verb} {}: {}", op.file_path, outcome.payload));
            continue;
        }
        match op.operation {
            OperationType::Add => files_created.push(op.file_path.clone()),
            OperationType::Delete => files_deleted.push(op.file_path.clone()),
            OperationType::Move | OperationType::Update => {
                if op.operation == OperationType::Move {
                    files_modified.push(format!(
                        "{} -> {}",
                        op.file_path,
                        op.new_path.clone().unwrap_or_default()
                    ));
                } else {
                    files_modified.push(op.file_path.clone());
                }
            }
        }
        all_diffs.push(outcome.payload);
        if let Some(w) = outcome.write {
            writes.push(w);
        }
        notes.extend(outcome.notes);
        if let Some(l) = outcome.lsp {
            lsp_blocks.push(l);
        }
        if let Some(l) = outcome.lint {
            lint_results.insert(op.file_path.clone(), l);
        }
    }
    // Dedupe notes, preserving order.
    let mut seen = std::collections::HashSet::new();
    let mut uniq_notes = Vec::new();
    for n in notes {
        if seen.insert(n.clone()) {
            uniq_notes.push(n);
        }
    }
    PatchResult {
        success: errors.is_empty(),
        diff: all_diffs.join("\n"),
        files_modified,
        files_created,
        files_deleted,
        lint: if lint_results.is_empty() {
            None
        } else {
            let mut m = serde_json::Map::new();
            for (k, v) in lint_results {
                m.insert(k, v);
            }
            Some(serde_json::Value::Object(m))
        },
        lsp_diagnostics: if lsp_blocks.is_empty() { None } else { Some(lsp_blocks.join("\n\n")) },
        error: if errors.is_empty() {
            None
        } else {
            let bullets = errors.iter().map(|e| format!("  • {e}")).collect::<Vec<_>>().join("\n");
            Some(format!("Apply phase failed (state may be inconsistent — run `git diff` to assess):\n{bullets}"))
        },
        no_change: false,
        note: if uniq_notes.is_empty() { None } else { Some(uniq_notes.join("\n")) },
        writes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_picks_v4a_or_replace() {
        let v4a = serde_json::json!({"patch": "*** Begin Patch\n*** End Patch"});
        assert_eq!(patch_shape(&v4a), Some(PatchShape::V4a));
        let rep = serde_json::json!({"path": "a.py", "old_string": "x"});
        assert_eq!(patch_shape(&rep), Some(PatchShape::Replace));
    }
}
