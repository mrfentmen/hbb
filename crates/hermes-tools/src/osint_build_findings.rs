//! Build a structured findings.json with evidence chains (stdlib-only port).
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/build_findings.py`
//! @ a6d60ed (221 LOC, ported 1:1).
//!
//! Aggregates cross_links.csv (entity_resolution output) and an optional
//! timing.json (timing_analysis output) into a single evidence-chain
//! document. Every finding traces to specific source rows; no naked claims.
//!
//! Output structure:
//! ```json
//! {
//!   "metadata": {...},
//!   "findings": [
//!     {
//!       "id": "F0001",
//!       "title": "...",
//!       "severity": "HIGH|MEDIUM|LOW",
//!       "confidence": "high|medium|low",
//!       "summary": "...",
//!       "evidence": [{"source": "...", "row": 12, "fields": {...}}],
//!       "sources": ["cross_links.csv"]
//!     }
//!   ]
//! }
//! ```
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream reads CSV with `csv.DictReader` (excel dialect). The parser
//!   below implements that dialect (`,` delimiter, `"` quoting with `""`
//!   escape, `\r\n`/`\n` line breaks, quoted embedded newlines); missing
//!   fields read as `""`, extra fields are dropped, all-blank rows are
//!   skipped. Byte-level error messages for malformed CSV differ.
//! - Upstream writes `json.dumps(payload, indent=2)`; here
//!   `serde_json::to_string_pretty` (also 2-space) is written with no
//!   trailing newline. Structure is identical; exact bytes may differ.
//! - Upstream `f"{value}"` scalar rendering is mirrored for null (`None`),
//!   bools (`True`/`False`), numbers, and strings. Container values render
//!   as compact JSON rather than Python `repr` (tests only use scalars).
//! - Upstream indexes `r['donor']` etc. directly (`KeyError` on a missing
//!   key aborts the run); here a missing timing key renders as `""`/`0`
//!   via the scalar helper instead of aborting. Observed timing fixtures
//!   always carry the keys, so the passing path is identical.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

use indexmap::IndexMap;
use serde_json::{json, Value};

/// Upstream `CONFIDENCE_ORDER`.
pub fn confidence_rank(confidence: &str) -> u8 {
    match confidence {
        "high" => 0,
        "medium" => 1,
        "low" => 2,
        _ => 3,
    }
}

/// Upstream `SEVERITY_ORDER`.
pub fn severity_rank(severity: &str) -> u8 {
    match severity {
        "HIGH" => 0,
        "MEDIUM" => 1,
        "LOW" => 2,
        _ => 3,
    }
}

/// Upstream `f"F{next_id:04d}"`.
pub fn finding_id(next_id: usize) -> String {
    format!("F{next_id:04}")
}

/// Upstream `print(f"Wrote {n} findings to {out}")`.
pub fn wrote_message(n_findings: usize, out: &str) -> String {
    format!("Wrote {n_findings} findings to {out}")
}

/// Typed failures. Paths are echoed; file contents never are.
#[derive(Debug, thiserror::Error)]
pub enum BuildFindingsError {
    /// Filesystem failure (missing cross-links file, unreadable timing file,
    /// unwritable output).
    #[error("io error: {0}")]
    Io(#[from] io::Error),
    /// Timing file is not valid JSON.
    #[error("invalid timing json in {path}: {message}")]
    InvalidTiming { path: String, message: String },
}

/// One cross-links.csv row: every CSV value is a string.
pub type CrossLinkRow = HashMap<String, String>;

/// Split one CSV text into records (excel dialect: `"` quoting, `""`
/// escape, embedded newlines inside quotes, `\r\n` or `\n` breaks).
fn csv_records(text: &str) -> Vec<Vec<String>> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
        } else if c == ',' {
            row.push(std::mem::take(&mut field));
        } else if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            records.push(std::mem::take(&mut row));
            any = false;
        } else if c == '\n' {
            row.push(std::mem::take(&mut field));
            records.push(std::mem::take(&mut row));
            any = false;
        } else {
            field.push(c);
        }
    }
    if any || !field.is_empty() || !row.is_empty() {
        row.push(field);
        records.push(row);
    }
    records
}

/// Upstream `_read_cross_links` (pure half): header row maps each record;
/// missing fields become `""`, extra fields are dropped, all-blank rows
/// are skipped.
pub fn parse_cross_links_csv(text: &str) -> Vec<CrossLinkRow> {
    let records = csv_records(text);
    if records.is_empty() {
        return Vec::new();
    }
    let header = &records[0];
    let mut out = Vec::new();
    for record in records.iter().skip(1) {
        if record.iter().all(|f| f.is_empty()) {
            continue;
        }
        let mut row = CrossLinkRow::with_capacity(header.len());
        for (i, key) in header.iter().enumerate() {
            row.insert(
                key.clone(),
                record.get(i).cloned().unwrap_or_default(),
            );
        }
        out.push(row);
    }
    out
}

/// Upstream `_read_cross_links` (file half).
pub fn read_cross_links(path: &Path) -> io::Result<Vec<CrossLinkRow>> {
    let text = fs::read_to_string(path)?;
    Ok(parse_cross_links_csv(&text))
}

fn row_str<'a>(row: &'a CrossLinkRow, key: &str) -> &'a str {
    row.get(key).map(String::as_str).unwrap_or("")
}

/// Upstream `r.get("confidence", "low")`: a missing column defaults to
/// `"low"`; a present-but-empty cell stays `""`.
fn confidence_of(row: &CrossLinkRow) -> &str {
    if row.contains_key("confidence") {
        row_str(row, "confidence")
    } else {
        "low"
    }
}

/// Python `f"{value}"` for JSON scalars: `None`, `True`/`False`, numbers
/// pass through, strings pass through, containers fall back to compact JSON.
pub fn py_scalar(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_else(|_| String::new())
        }
    }
}

/// Python truthiness for the `significant` flag (`None`/`False`/`0`/`""`
/// and empty containers are falsy).
pub fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Pure core of upstream `build_findings`: rows plus an already-parsed
/// timing payload in, findings payload out. File reading/writing lives in
/// [`build_findings`] so tests run without touching the filesystem.
///
/// `cross_links_path` / `timing_path` are recorded verbatim in `metadata`,
/// exactly as upstream records its arguments.
pub fn assemble_findings(
    rows: &[CrossLinkRow],
    timing: Option<&Value>,
    cross_links_path: &str,
    timing_path: Option<&str>,
    bundled_threshold: usize,
) -> Value {
    let mut findings: Vec<Value> = Vec::new();
    let mut next_id: usize = 1;

    // 1. Match-based findings, grouped by (left_normalized, right_normalized)
    //    in first-seen order (upstream `defaultdict` insertion order).
    let mut grouped: IndexMap<(String, String), Vec<usize>> = IndexMap::new();
    for (i, row) in rows.iter().enumerate() {
        grouped
            .entry((
                row_str(row, "left_normalized").to_string(),
                row_str(row, "right_normalized").to_string(),
            ))
            .or_default()
            .push(i);
    }
    for ((left_norm, right_norm), idxs) in &grouped {
        if left_norm.is_empty() || right_norm.is_empty() {
            continue;
        }
        let mut best = idxs[0];
        for &i in idxs.iter().skip(1) {
            if confidence_rank(confidence_of(&rows[i])) < confidence_rank(confidence_of(&rows[best]))
            {
                best = i;
            }
        }
        let best_row = &rows[best];
        let id = finding_id(next_id);
        next_id += 1;
        let evidence: Vec<Value> = idxs
            .iter()
            .map(|&i| {
                let r = &rows[i];
                json!({
                    "source": "cross_links.csv",
                    "row": i,
                    "fields": {
                        "match_type": row_str(r, "match_type"),
                        "confidence": row_str(r, "confidence"),
                        "left_name": row_str(r, "left_name"),
                        "right_name": row_str(r, "right_name"),
                        "overlap_ratio": row_str(r, "overlap_ratio"),
                        "shared_tokens": row_str(r, "shared_tokens"),
                    },
                })
            })
            .collect();
        findings.push(json!({
            "id": id,
            "title": format!(
                "Entity match: {} \u{2194} {}",
                row_str(best_row, "left_name"),
                row_str(best_row, "right_name"),
            ),
            "severity": if confidence_of(best_row) == "high" { "MEDIUM" } else { "LOW" },
            "confidence": confidence_of(best_row),
            "summary": format!(
                "{} cross-link record(s) tie '{}' to '{}' (best tier: {}).",
                idxs.len(),
                row_str(best_row, "left_name"),
                row_str(best_row, "right_name"),
                row_str(best_row, "match_type"),
            ),
            "evidence": evidence,
            "sources": ["cross_links.csv"],
        }));
    }

    // 2. Bundled-donations heuristic: many distinct left names, same right.
    let mut by_right: IndexMap<String, (HashSet<String>, Vec<usize>)> = IndexMap::new();
    for (i, row) in rows.iter().enumerate() {
        let right = row_str(row, "right_normalized");
        let left_raw = row_str(row, "left_name").trim();
        if !right.is_empty() && !left_raw.is_empty() {
            let entry = by_right.entry(right.to_string()).or_default();
            entry.0.insert(left_raw.to_string());
            entry.1.push(i);
        }
    }
    for (_, (lefts, idxs)) in &by_right {
        if lefts.len() < bundled_threshold {
            continue;
        }
        let right_raw = row_str(&rows[idxs[0]], "right_name");
        let id = finding_id(next_id);
        next_id += 1;
        let evidence: Vec<Value> = idxs
            .iter()
            .map(|&i| {
                let r = &rows[i];
                json!({
                    "source": "cross_links.csv",
                    "row": i,
                    "fields": {
                        "left_name": row_str(r, "left_name"),
                        "match_type": row_str(r, "match_type"),
                    },
                })
            })
            .collect();
        findings.push(json!({
            "id": id,
            "title": format!(
                "Bundled cross-links: {} distinct left entities \u{2194} '{}'",
                lefts.len(),
                right_raw,
            ),
            "severity": "HIGH",
            "confidence": "medium",
            "summary": format!(
                "{} distinct left-side entities link to '{}'. Pattern suggests coordinated relationship (e.g. bundled donations, multi-vendor employer).",
                lefts.len(),
                right_raw,
            ),
            "evidence": evidence,
            "sources": ["cross_links.csv"],
        }));
    }

    // 3. Timing-based findings.
    if let Some(payload) = timing {
        let results: &[Value] = payload
            .get("results")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for r in results {
            if !is_truthy(r.get("significant")) {
                continue;
            }
            let p_value = r.get("p_value").and_then(Value::as_f64).unwrap_or(0.0);
            let id = finding_id(next_id);
            next_id += 1;
            findings.push(json!({
                "id": id,
                "title": format!(
                    "Donation timing significantly clusters near awards: {} \u{2194} {}",
                    r.get("donor").map(py_scalar).unwrap_or_default(),
                    r.get("recipient").map(py_scalar).unwrap_or_default(),
                ),
                "severity": if p_value < 0.01 { "HIGH" } else { "MEDIUM" },
                "confidence": "medium",
                "summary": format!(
                    "Mean nearest-award distance {} days (null {} days). p={}, effect size {} SD. {} donations, {} awards.",
                    r.get("observed_mean_days").map(py_scalar).unwrap_or_default(),
                    r.get("null_mean_days").map(py_scalar).unwrap_or_default(),
                    r.get("p_value").map(py_scalar).unwrap_or_default(),
                    r.get("effect_size_sd").map(py_scalar).unwrap_or_default(),
                    r.get("n_donations").map(py_scalar).unwrap_or_default(),
                    r.get("n_award_dates").map(py_scalar).unwrap_or_default(),
                ),
                "evidence": [{"source": "timing.json", "row": Value::Null, "fields": r}],
                "sources": ["timing.json"],
            }));
        }
    }

    // Sort: severity → confidence → id.
    findings.sort_by(|a, b| {
        (
            severity_rank(a.get("severity").and_then(Value::as_str).unwrap_or("")),
            confidence_rank(
                a.get("confidence")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            ),
            a.get("id").and_then(Value::as_str).unwrap_or(""),
        )
            .cmp(&(
                severity_rank(b.get("severity").and_then(Value::as_str).unwrap_or("")),
                confidence_rank(
                    b.get("confidence")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                ),
                b.get("id").and_then(Value::as_str).unwrap_or(""),
            ))
    });

    json!({
        "metadata": {
            "n_findings": findings.len(),
            "cross_links_path": cross_links_path,
            "timing_path": timing_path,
            "bundled_threshold": bundled_threshold,
        },
        "findings": findings,
    })
}

/// Upstream `build_findings`: read inputs, assemble, write `out_path`,
/// return the payload. A missing timing file is skipped (upstream
/// `Path.exists()` gate); a present-but-invalid one is an error.
pub fn build_findings(
    cross_links_path: &Path,
    timing_path: Option<&Path>,
    out_path: &Path,
    bundled_threshold: usize,
) -> Result<Value, BuildFindingsError> {
    let rows = read_cross_links(cross_links_path)?;
    let timing: Option<Value> = match timing_path {
        Some(p) if p.exists() => {
            let text = fs::read_to_string(p)?;
            let label = p.to_string_lossy().to_string();
            Some(serde_json::from_str(&text).map_err(|e| {
                BuildFindingsError::InvalidTiming {
                    path: label,
                    message: e.to_string(),
                }
            })?)
        }
        _ => None,
    };
    let payload = assemble_findings(
        &rows,
        timing.as_ref(),
        &cross_links_path.to_string_lossy(),
        timing_path.map(|p| p.to_string_lossy().to_string()).as_deref(),
        bundled_threshold,
    );
    fs::write(
        out_path,
        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string()),
    )?;
    Ok(payload)
}
