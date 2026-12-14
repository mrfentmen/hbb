//! Diff ruff + ty diagnostic reports between two git refs.
//!
//! PARITY: scripts/lint_diff.py @ a6d60ed (207 LOC, ported 1:1).
//!
//! Produces the same Markdown summary the Python script prints to
//! `$GITHUB_STEP_SUMMARY` / PR comments: per-tool totals with a delta emoji,
//! rule-count tables, and first-entry listings for new vs fixed issues.
//! Diagnostics compare by a stable key (path, rule, message) so line-only
//! shifts from unrelated edits count as the same issue.
//!
//! DOCUMENTED DIVERGENCES:
//! - Ordering is deterministic: diff outputs sort by (path, rule, message)
//!   and rule counts break ties by first encounter (matching
//!   `Counter.most_common`). Upstream iterates `set`s, whose order varies
//!   with `PYTHONHASHSEED`; no pinned output can depend on it.
//! - `relpath` is lexical (no filesystem access): absolute paths under the
//!   current directory strip to relative; absolute paths elsewhere keep
//!   their `..`-prefixed relative form when computable, else the original.
//!   Upstream `os.path.relpath` can raise `ValueError` (kept as-is) on
//!   Windows drive splits; this port keeps the original there too.
//! - Invalid UTF-8 or unreadable files warn to stderr and yield `[]`
//!   (fail-open like the missing/empty cases). Upstream only catches
//!   `JSONDecodeError`, so a raw undecodable file would raise.
//! - Non-object JSON array elements and non-string scalar fields fall back
//!   to the same defaults (fail-open); upstream would raise `AttributeError`
//!   on a non-dict element. Machine-generated ruff/ty reports are always
//!   objects, so this is unreachable on real inputs.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

/// One normalized diagnostic from either tool.
///
/// PARITY: the `{"tool", "rule", "path", "line", "message"}` dicts built by
/// `_normalize_ruff` / `_normalize_ty`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Diagnostic {
    /// `"ruff"` or `"ty"`.
    pub tool: String,
    /// Ruff `code` / ty `check_name` (`"unknown"` fallback).
    pub rule: String,
    /// Repo-relative path (ruff absolute paths are relativized).
    pub path: String,
    /// 1-based line number (`0` when the report omits it).
    pub line: i64,
    /// Human-readable message.
    pub message: String,
}

/// Default entry cap for [`section`] (upstream `limit: int = 25`).
pub const SECTION_LIMIT: usize = 25;
/// Max rule rows before the `_+N more rules_` overflow line.
pub const SECTION_RULE_CAP: usize = 15;

/// Whether a report file counts as available.
///
/// PARITY: `path.exists() and path.stat().st_size > 0` in `main`.
pub fn is_report_available(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.len() > 0)
        .unwrap_or(false)
}

/// Load a JSON report file as a list of entries.
///
/// PARITY: `_load_json`. `None`, missing, or empty files yield `[]`.
/// Unparseable JSON warns to stderr and yields `[]`; a top-level
/// non-array also yields `[]`. A leading UTF-8 BOM is stripped
/// (`utf-8-sig`).
pub fn load_json(path: Option<&Path>) -> Vec<Value> {
    let p = match path {
        Some(p) => p,
        None => return Vec::new(),
    };
    let meta = match fs::metadata(p) {
        Ok(m) => m,
        Err(_) => return Vec::new(),
    };
    if meta.len() == 0 {
        return Vec::new();
    }
    let raw = match fs::read(p) {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    let raw = raw
        .strip_prefix(b"\xEF\xBB\xBF")
        .map(|s| s.to_vec())
        .unwrap_or(raw);
    let text = match String::from_utf8(raw) {
        Ok(t) => t,
        Err(err) => {
            eprintln!("warning: could not parse {}: {err}", p.display());
            return Vec::new();
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Array(items)) => items,
        Ok(_) => Vec::new(),
        Err(err) => {
            eprintln!("warning: could not parse {}: {err}", p.display());
            Vec::new()
        }
    }
}

/// Normalize raw ruff JSON entries (`{code, filename, location.row, message}`).
///
/// PARITY: `_normalize_ruff`, including the `or "unknown"` fallback for
/// falsy codes and relativizing absolute filenames to the repo root.
pub fn normalize_ruff(entries: &[Value]) -> Vec<Diagnostic> {
    entries
        .iter()
        .map(|e| {
            let rule = match e.get("code") {
                Some(Value::String(s)) if !s.is_empty() => s.clone(),
                _ => "unknown".to_string(),
            };
            let filename = json_string_or_empty(e.get("filename"));
            let line = e.get("location").and_then(|l| l.get("row"));
            Diagnostic {
                tool: "ruff".to_string(),
                rule,
                path: relativize_to_cwd(&filename),
                line: json_line(line),
                message: json_string_or_empty(e.get("message")),
            }
        })
        .collect()
}

/// Normalize raw ty gitlab-JSON entries.
///
/// PARITY: `_normalize_ty`
/// (`{check_name, location.path, location.positions.begin.line, description}`).
pub fn normalize_ty(entries: &[Value]) -> Vec<Diagnostic> {
    entries
        .iter()
        .map(|e| {
            let loc = e.get("location");
            let positions = loc.and_then(|l| l.get("positions"));
            let begin = positions.and_then(|p| p.get("begin"));
            Diagnostic {
                tool: "ty".to_string(),
                rule: match e.get("check_name") {
                    None | Some(Value::Null) => "unknown".to_string(),
                    Some(Value::String(s)) => s.clone(),
                    Some(other) => other.to_string(),
                },
                path: json_string_or_empty(loc.and_then(|l| l.get("path"))),
                line: json_line(begin.and_then(|b| b.get("line"))),
                message: json_string_or_empty(e.get("description")),
            }
        })
        .collect()
}

/// Stable diagnostic identity across commits: (path, rule, message).
///
/// PARITY: `_key`. The line is intentionally omitted so unrelated edits
/// above an issue do not flag it as new. (The upstream docstring says
/// `(file, rule, line)` but the code keys on the message; this port keys
/// on the message like the code does.)
pub fn diagnostic_key(d: &Diagnostic) -> (String, String, String) {
    (d.path.clone(), d.rule.clone(), d.message.clone())
}

/// Split base/head diagnostics into (new, fixed, unchanged).
///
/// PARITY: `_diff`. New entries come from the head map (current line
/// numbers), fixed entries from the base map, unchanged entries from the
/// head map. Last duplicate wins, as with the upstream dict comprehensions.
pub fn diff_diagnostics(
    base: &[Diagnostic],
    head: &[Diagnostic],
) -> (Vec<Diagnostic>, Vec<Diagnostic>, Vec<Diagnostic>) {
    let mut base_map: BTreeMap<(String, String, String), Diagnostic> = BTreeMap::new();
    for d in base {
        base_map.insert(diagnostic_key(d), d.clone());
    }
    let mut head_map: BTreeMap<(String, String, String), Diagnostic> = BTreeMap::new();
    for d in head {
        head_map.insert(diagnostic_key(d), d.clone());
    }
    let mut new_issues = Vec::new();
    let mut fixed_issues = Vec::new();
    let mut unchanged = Vec::new();
    for (k, v) in &head_map {
        if base_map.contains_key(k) {
            unchanged.push(v.clone());
        } else {
            new_issues.push(v.clone());
        }
    }
    for (k, v) in &base_map {
        if !head_map.contains_key(k) {
            fixed_issues.push(v.clone());
        }
    }
    (new_issues, fixed_issues, unchanged)
}

/// Count entries per rule, most-common first.
///
/// PARITY: `_rule_counts` (`Counter.most_common`): descending count,
/// ties in first-encounter order.
pub fn rule_counts(entries: &[Diagnostic]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize, usize)> = Vec::new();
    for (idx, e) in entries.iter().enumerate() {
        match counts.iter_mut().find(|(r, _, _)| *r == e.rule) {
            Some(slot) => slot.1 += 1,
            None => counts.push((e.rule.clone(), 1, idx)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
    counts
        .into_iter()
        .map(|(rule, count, _| (rule, count)))
        .collect()
}

/// Render one Markdown issue section with a rule table + first entries.
///
/// PARITY: `_section`, byte-for-byte layout (header, `| Rule | Count |`
/// table capped at 15 rows, `<details>` block capped at `limit`).
pub fn section(title: &str, entries: &[Diagnostic], limit: usize) -> String {
    if entries.is_empty() {
        return format!("**{title}:** none\n");
    }
    let mut lines: Vec<String> = vec![format!("**{title} ({}):**\n", entries.len())];
    let counts = rule_counts(entries);
    lines.push("| Rule | Count |".to_string());
    lines.push("| --- | ---: |".to_string());
    for (rule, count) in counts.iter().take(SECTION_RULE_CAP) {
        lines.push(format!("| `{rule}` | {count} |"));
    }
    if counts.len() > SECTION_RULE_CAP {
        lines.push(format!(
            "| _+{} more rules_ | |",
            counts.len() - SECTION_RULE_CAP
        ));
    }
    lines.push(String::new());
    lines.push("<details><summary>First entries</summary>\n".to_string());
    lines.push("```".to_string());
    for e in entries.iter().take(limit) {
        lines.push(format!("{}:{}: [{}] {}", e.path, e.line, e.rule, e.message));
    }
    if entries.len() > limit {
        lines.push(format!("... and {} more", entries.len() - limit));
    }
    lines.push("```".to_string());
    lines.push("</details>\n".to_string());
    lines.join("\n")
}

/// Render one tool's report block.
///
/// PARITY: `_tool_report`, including the 🆕/✅/➖ delta emoji and the
/// base-unavailable note.
pub fn tool_report(
    tool_name: &str,
    base: &[Diagnostic],
    head: &[Diagnostic],
    base_available: bool,
) -> String {
    let (new_issues, fixed_issues, unchanged) = diff_diagnostics(base, head);
    let delta = head.len() as i64 - base.len() as i64;
    let delta_str = if delta > 0 {
        format!("+{delta}")
    } else {
        delta.to_string()
    };
    let emoji = if delta > 0 {
        "🆕"
    } else if delta < 0 {
        "✅"
    } else {
        "➖"
    };
    let mut lines = vec![format!("## {tool_name}\n")];
    if !base_available {
        lines.push(
            "_Base report unavailable (likely main has no config for this tool yet); \
             treating all head diagnostics as new._\n"
                .to_string(),
        );
    }
    lines.push(format!(
        "**Total:** {} on HEAD, {} on base ({emoji} {delta_str})\n",
        head.len(),
        base.len()
    ));
    lines.push(section("🆕 New issues", &new_issues, SECTION_LIMIT));
    lines.push(section("✅ Fixed issues", &fixed_issues, SECTION_LIMIT));
    lines.push(format!(
        "**Unchanged:** {} pre-existing issues carried over.\n",
        unchanged.len()
    ));
    lines.join("\n")
}

/// Render the full two-tool Markdown summary.
///
/// PARITY: the `buf` assembly in `main` (`# 🔎 Lint report ...` header,
/// ruff block, ty block, never-fails footer). Argument parsing and file
/// I/O stay with the caller (a CI step owns `--base-ruff` etc.).
// `clippy::too_many_arguments` allowed: the parameter set mirrors the
// upstream `main` report assembly 1:1 (matching the session_search precedent).
#[allow(clippy::too_many_arguments)]
pub fn render_lint_report(
    base_ref: &str,
    head_ref: &str,
    base_ruff: &[Diagnostic],
    head_ruff: &[Diagnostic],
    base_ty: &[Diagnostic],
    head_ty: &[Diagnostic],
    base_ruff_available: bool,
    base_ty_available: bool,
) -> String {
    let mut buf = vec![format!("# 🔎 Lint report: `{head_ref}` vs `{base_ref}`\n")];
    buf.push(tool_report(
        "ruff",
        base_ruff,
        head_ruff,
        base_ruff_available,
    ));
    buf.push(tool_report(
        "ty (type checker)",
        base_ty,
        head_ty,
        base_ty_available,
    ));
    buf.push(
        "_Diagnostics are surfaced as warnings — this check never fails the build._\n".to_string(),
    );
    buf.join("\n")
}

fn json_string_or_empty(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        // Unreachable for real reports (strings handled above); stringify
        // scalars the way the Python f-strings would.
        Some(other) => other.as_str().map(str::to_string).unwrap_or_else(|| other.to_string()),
    }
}

fn json_line(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| {
                n.as_u64()
                    .and_then(|u| i64::try_from(u).ok())
            })
            .unwrap_or(0),
        _ => 0,
    }
}

fn lexical_normalize(path: &Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut out = std::path::PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                // Keep leading `..` (unresolvable above the start); pop only
                // a trailing normal segment. Never push `..` onto a root.
                let can_pop = matches!(
                    out.components().next_back(),
                    Some(Component::Normal(_))
                );
                if can_pop {
                    out.pop();
                } else if !out.is_absolute() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// Mirror `os.path.relpath(filename)` against the process working directory.
fn relativize_to_cwd(filename: &str) -> String {
    if filename.is_empty() {
        return String::new();
    }
    let path = Path::new(filename);
    if !path.is_absolute() {
        // `relpath` of an already-relative path normalizes `.`/`..`.
        // An empty normalization (input `"."`) falls back to the input,
        // matching the upstream `except ValueError: pass` keep-original.
        let norm = lexical_normalize(path);
        if norm.as_os_str().is_empty() {
            return filename.to_string();
        }
        return norm.to_string_lossy().into_owned();
    }
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(_) => return filename.to_string(),
    };
    let base: Vec<_> = cwd.components().collect();
    let target: Vec<_> = path.components().collect();
    let mut common = 0;
    while common < base.len() && common < target.len() && base[common] == target[common] {
        common += 1;
    }
    if common == 0 {
        return filename.to_string();
    }
    let mut out = std::path::PathBuf::new();
    for _ in common..base.len() {
        out.push("..");
    }
    for comp in &target[common..] {
        out.push(comp.as_os_str());
    }
    if out.as_os_str().is_empty() {
        return ".".to_string();
    }
    out.to_string_lossy().into_owned()
}
