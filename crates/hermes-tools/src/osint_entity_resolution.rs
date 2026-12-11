//! Cross-source entity name resolution (exact / fuzzy / token-overlap).
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/entity_resolution.py`
//! @ a6d60ed (228 LOC, ported 1:1).
//!
//! Given two CSV files with name columns, find candidate matches with three
//! tiers of normalization:
//!
//!   1. `exact` — normalized strings equal
//!   2. `fuzzy` — sorted-token (word-bag) match
//!   3. `token_overlap` — >=60% Jaccard overlap on >=4-char tokens, >=2 shared
//!
//! Output CSV columns (upstream order):
//! `match_type, confidence, left_name, right_name, left_normalized,
//! right_normalized, left_row, right_row, overlap_ratio, shared_tokens`.
//!
//! The `_normalize.py` helpers (`normalize_name`, `normalize_aggressive`,
//! `token_overlap_ratio`) are embedded here so this crate gains no new
//! dependency; the token lists and formulas are verbatim.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `[^\w\s]` uses Unicode word characters; Rust keeps
//!   `char::is_alphanumeric` plus `_` as word. ASCII payloads — every
//!   upstream case — match exactly.
//! - Python `str.upper()` vs Rust `to_uppercase()` differ on exotic
//!   casings; ASCII is identical.
//! - Python `len(token)` counts codepoints; Rust uses `chars().count()` to
//!   match (not byte length).
//! - Python `csv` blank-line handling (`[]` skipped) is matched by skipping
//!   empty records; `QUOTE_MINIMAL` escaping and `\r\n` line endings are
//!   implemented on std only.
//! - Upstream exits via `SystemExit` on a missing name column; Rust returns
//!   [`EntityResolutionError::MissingColumn`] with the same text.
//! - Upstream `open(out, "w")` creates no parent dirs; this port does not
//!   either (no `mkdir -p`).

use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Legal suffix / corporate boilerplate stripped during normalization.
///
/// PARITY: `_SUFFIX_TOKENS` in `_normalize.py` @ a6d60ed.
pub const SUFFIX_TOKENS: [&str; 41] = [
    "INC",
    "INCORPORATED",
    "LLC",
    "LLP",
    "LP",
    "LTD",
    "LIMITED",
    "CORP",
    "CORPORATION",
    "CO",
    "COMPANY",
    "GROUP",
    "GRP",
    "HOLDINGS",
    "HOLDING",
    "PARTNERS",
    "ASSOCIATES",
    "INTERNATIONAL",
    "INTL",
    "ENTERPRISES",
    "ENTERPRISE",
    "SERVICES",
    "SERVICE",
    "SVCS",
    "SOLUTIONS",
    "MANAGEMENT",
    "MGMT",
    "CONSULTING",
    "TECHNOLOGY",
    "TECHNOLOGIES",
    "TECH",
    "INDUSTRIES",
    "INDUSTRY",
    "AMERICA",
    "AMERICAN",
    "USA",
    "US",
    "PLLC",
    "PC",
    "TRUST",
    "FOUNDATION",
];

/// Default Jaccard threshold for the `token_overlap` tier.
///
/// PARITY: `overlap_threshold=0.60` default in `resolve()`.
pub const DEFAULT_OVERLAP_THRESHOLD: f64 = 0.60;

/// Default minimum shared tokens for the `token_overlap` tier.
///
/// PARITY: `min_shared=2` default in `resolve()`.
pub const DEFAULT_MIN_SHARED: usize = 2;

/// Minimum token length for overlap matching.
///
/// PARITY: `min_len=4` default in `name_tokens()`.
pub const MIN_TOKEN_LEN: usize = 4;

/// Output CSV header, in upstream `fieldnames` order.
pub const FIELDNAMES: [&str; 10] = [
    "match_type",
    "confidence",
    "left_name",
    "right_name",
    "left_normalized",
    "right_normalized",
    "left_row",
    "right_row",
    "overlap_ratio",
    "shared_tokens",
];

/// Typed failures for entity resolution.
#[derive(Debug, thiserror::Error)]
pub enum EntityResolutionError {
    /// Name column missing from the CSV header (upstream `SystemExit` text).
    #[error("{0}")]
    MissingColumn(String),
    /// File read/write failure (path included).
    #[error("{0}")]
    Io(String),
}

impl From<std::io::Error> for EntityResolutionError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// Confidence label for a match tier.
///
/// PARITY: `CONFIDENCE` dict (`exact` → high, `fuzzy` → medium,
/// `token_overlap` → low).
pub fn confidence_for(match_type: &str) -> &'static str {
    match match_type {
        "exact" => "high",
        "fuzzy" => "medium",
        _ => "low",
    }
}

fn is_suffix(token: &str) -> bool {
    SUFFIX_TOKENS.contains(&token)
}

/// Standard normalization: uppercase, strip suffixes, drop punctuation.
///
/// PARITY: `normalize_name()` in `_normalize.py`.
pub fn normalize_name(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let mut spaced = String::with_capacity(name.len());
    for c in name.to_uppercase().chars() {
        if c == '_' || c.is_alphanumeric() || c.is_whitespace() {
            spaced.push(c);
        } else {
            spaced.push(' ');
        }
    }
    spaced
        .split_whitespace()
        .filter(|t| !is_suffix(t))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Aggressive normalization: sorted unique tokens (word-bag).
///
/// PARITY: `normalize_aggressive()` in `_normalize.py`.
pub fn normalize_aggressive(name: &str) -> String {
    let base = normalize_name(name);
    if base.is_empty() {
        return String::new();
    }
    let mut toks: Vec<&str> = base.split(' ').collect();
    toks.sort_unstable();
    toks.dedup();
    toks.join(" ")
}

/// Token set used for overlap matching (tokens with `>= min_len` chars).
///
/// PARITY: `name_tokens()` in `_normalize.py`.
pub fn name_tokens(name: &str, min_len: usize) -> HashSet<String> {
    let base = normalize_name(name);
    if base.is_empty() {
        return HashSet::new();
    }
    base.split(' ')
        .filter(|t| t.chars().count() >= min_len)
        .map(ToString::to_string)
        .collect()
}

/// Jaccard-style overlap over `>=4`-char tokens.
///
/// PARITY: `token_overlap_ratio()` in `_normalize.py`; returns
/// `(ratio, shared count)`, `(0.0, 0)` when either side is empty or disjoint.
pub fn token_overlap_ratio(left: &str, right: &str) -> (f64, usize) {
    let a = name_tokens(left, MIN_TOKEN_LEN);
    let b = name_tokens(right, MIN_TOKEN_LEN);
    if a.is_empty() || b.is_empty() {
        return (0.0, 0);
    }
    let shared = a.intersection(&b).count();
    if shared == 0 {
        return (0.0, 0);
    }
    let union = a.len() + b.len() - shared;
    (shared as f64 / union as f64, shared)
}

/// Python `repr()` for a string: single quotes with backslash/quote/newline
/// escapes (matches `f"{col!r}"` in the missing-column message).
pub fn python_repr(raw: &str) -> String {
    let mut inner = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '\\' => inner.push_str("\\\\"),
            '\'' => inner.push_str("\\'"),
            '\n' => inner.push_str("\\n"),
            '\r' => inner.push_str("\\r"),
            '\t' => inner.push_str("\\t"),
            _ => inner.push(c),
        }
    }
    format!("'{inner}'")
}

fn format_fieldnames(fieldnames: Option<&[String]>) -> String {
    match fieldnames {
        None => "None".to_string(),
        Some(names) => {
            let parts: Vec<String> = names.iter().map(|n| python_repr(n)).collect();
            format!("[{}]", parts.join(", "))
        }
    }
}

/// Upstream missing-column text:
/// `Column 'x' not in path. Available: [...]`.
pub fn missing_column_message(
    name_col: &str,
    path: &str,
    fieldnames: Option<&[String]>,
) -> String {
    format!(
        "Column {} not in {}. Available: {}",
        python_repr(name_col),
        path,
        format_fieldnames(fieldnames)
    )
}

/// One CSV row plus its zero-based DictReader index (`__row__` upstream).
#[derive(Debug, Clone)]
pub struct NamedRow {
    pub fields: HashMap<String, String>,
    pub index: usize,
}

impl NamedRow {
    pub fn get(&self, col: &str) -> &str {
        self.fields.get(col).map(String::as_str).unwrap_or("")
    }
}

/// Parse one CSV body with the `excel` dialect upstream `csv.reader` uses.
pub fn parse_csv_records(text: &str) -> Vec<Vec<String>> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut record: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    let mut seen_any = false;
    while let Some(c) = chars.next() {
        seen_any = true;
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => record.push(std::mem::take(&mut field)),
            '\r' if !in_quotes => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
                seen_any = false;
            }
            '\n' if !in_quotes => {
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
                seen_any = false;
            }
            _ => field.push(c),
        }
    }
    if seen_any || !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    records
}

fn is_blank_record(rec: &[String]) -> bool {
    rec.is_empty() || (rec.len() == 1 && rec[0].is_empty())
}

/// Read a named-column CSV, enforcing the header contract.
///
/// PARITY: `_read_csv()` — `__row__` is the zero-based DictReader index.
pub fn read_named_csv(
    path: &Path,
    name_col: &str,
) -> Result<(Vec<String>, Vec<NamedRow>), EntityResolutionError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| EntityResolutionError::Io(format!("cannot read {}: {e}", path.display())))?;
    let records = parse_csv_records(&text);
    if records.is_empty() {
        return Err(EntityResolutionError::MissingColumn(missing_column_message(
            name_col,
            &path.display().to_string(),
            None,
        )));
    }
    let fieldnames = records[0].clone();
    if !fieldnames.iter().any(|h| h == name_col) {
        return Err(EntityResolutionError::MissingColumn(missing_column_message(
            name_col,
            &path.display().to_string(),
            Some(&fieldnames),
        )));
    }
    let mut rows = Vec::new();
    for rec in records.into_iter().skip(1) {
        if is_blank_record(&rec) {
            continue;
        }
        let mut fields = HashMap::with_capacity(fieldnames.len());
        for (i, col) in fieldnames.iter().enumerate() {
            let v = rec.get(i).cloned().unwrap_or_default();
            fields.insert(col.clone(), v);
        }
        let index = rows.len();
        rows.push(NamedRow { fields, index });
    }
    Ok((fieldnames, rows))
}

/// Index rows by exact-normalized and aggressive (sorted-token) form.
///
/// PARITY: `_build_index()`; values are positions into `rows`.
pub fn build_index(
    rows: &[NamedRow],
    name_col: &str,
) -> (HashMap<String, Vec<usize>>, HashMap<String, Vec<usize>>) {
    let mut exact: HashMap<String, Vec<usize>> = HashMap::new();
    let mut aggressive: HashMap<String, Vec<usize>> = HashMap::new();
    for (pos, row) in rows.iter().enumerate() {
        let raw = row.get(name_col);
        let n = normalize_name(raw);
        if !n.is_empty() {
            exact.entry(n).or_default().push(pos);
        }
        let a = normalize_aggressive(raw);
        if !a.is_empty() {
            aggressive.entry(a).or_default().push(pos);
        }
    }
    (exact, aggressive)
}

/// One match row, in [`FIELDNAMES`] order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchRow {
    pub match_type: String,
    pub confidence: String,
    pub left_name: String,
    pub right_name: String,
    pub left_normalized: String,
    pub right_normalized: String,
    pub left_row: usize,
    pub right_row: usize,
    pub overlap_ratio: String,
    pub shared_tokens: String,
}

impl MatchRow {
    pub fn to_record(&self) -> [String; 10] {
        [
            self.match_type.clone(),
            self.confidence.clone(),
            self.left_name.clone(),
            self.right_name.clone(),
            self.left_normalized.clone(),
            self.right_normalized.clone(),
            self.left_row.to_string(),
            self.right_row.to_string(),
            self.overlap_ratio.clone(),
            self.shared_tokens.clone(),
        ]
    }
}

fn format_ratio(ratio: f64) -> String {
    if ratio == 0.0 {
        String::new()
    } else {
        format!("{ratio:.3}")
    }
}

fn format_shared(shared: usize) -> String {
    if shared == 0 {
        String::new()
    } else {
        shared.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn emit(
    out: &mut Vec<MatchRow>,
    seen: &mut HashSet<(usize, usize, String)>,
    match_type: &str,
    left: &NamedRow,
    right: &NamedRow,
    left_col: &str,
    right_col: &str,
    ratio: f64,
    shared: usize,
) {
    let left_raw = left.get(left_col).to_string();
    let right_raw = right.get(right_col).to_string();
    let key = (left.index, right.index, match_type.to_string());
    if !seen.insert(key) {
        return;
    }
    out.push(MatchRow {
        match_type: match_type.to_string(),
        confidence: confidence_for(match_type).to_string(),
        left_name: left_raw.clone(),
        right_name: right_raw.clone(),
        left_normalized: normalize_name(&left_raw),
        right_normalized: normalize_name(&right_raw),
        left_row: left.index,
        right_row: right.index,
        overlap_ratio: format_ratio(ratio),
        shared_tokens: format_shared(shared),
    });
}

/// Options for [`resolve_records`] / [`resolve`].
#[derive(Debug, Clone, Copy)]
pub struct ResolveOptions {
    pub overlap_threshold: f64,
    pub min_shared: usize,
    pub skip_overlap: bool,
}

impl Default for ResolveOptions {
    fn default() -> Self {
        Self {
            overlap_threshold: DEFAULT_OVERLAP_THRESHOLD,
            min_shared: DEFAULT_MIN_SHARED,
            skip_overlap: false,
        }
    }
}

/// In-memory three-pass match (exact / fuzzy via index, then token overlap).
///
/// PARITY: the two passes inside `resolve()`.
pub fn resolve_records(
    left_rows: &[NamedRow],
    left_col: &str,
    right_rows: &[NamedRow],
    right_col: &str,
    options: ResolveOptions,
) -> Vec<MatchRow> {
    let (right_exact, right_aggressive) = build_index(right_rows, right_col);
    let mut out: Vec<MatchRow> = Vec::new();
    let mut seen: HashSet<(usize, usize, String)> = HashSet::new();

    for lrow in left_rows {
        let raw = lrow.get(left_col);
        let n = normalize_name(raw);
        if n.is_empty() {
            continue;
        }
        if let Some(hits) = right_exact.get(&n) {
            for &pos in hits {
                emit(
                    &mut out,
                    &mut seen,
                    "exact",
                    lrow,
                    &right_rows[pos],
                    left_col,
                    right_col,
                    0.0,
                    0,
                );
            }
        }
        let a = normalize_aggressive(raw);
        if !a.is_empty() {
            if let Some(hits) = right_aggressive.get(&a) {
                for &pos in hits {
                    emit(
                        &mut out,
                        &mut seen,
                        "fuzzy",
                        lrow,
                        &right_rows[pos],
                        left_col,
                        right_col,
                        0.0,
                        0,
                    );
                }
            }
        }
    }

    if !options.skip_overlap {
        for lrow in left_rows {
            let l_raw = lrow.get(left_col);
            if normalize_name(l_raw).is_empty() {
                continue;
            }
            for rrow in right_rows {
                let (ratio, shared) = token_overlap_ratio(l_raw, rrow.get(right_col));
                if ratio >= options.overlap_threshold && shared >= options.min_shared {
                    emit(
                        &mut out,
                        &mut seen,
                        "token_overlap",
                        lrow,
                        rrow,
                        left_col,
                        right_col,
                        ratio,
                        shared,
                    );
                }
            }
        }
    }

    out
}

/// Quote one CSV field like Python `QUOTE_MINIMAL`.
pub fn escape_csv_field(field: &str) -> String {
    if field.contains('"') || field.contains(',') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Render matches as CSV text with header and `\r\n` line endings.
///
/// PARITY: upstream `csv.DictWriter` defaults.
pub fn rows_to_csv(rows: &[MatchRow]) -> String {
    let mut out = String::new();
    out.push_str(&FIELDNAMES.join(","));
    out.push_str("\r\n");
    for row in rows {
        let record = row.to_record();
        let line: Vec<String> = record.iter().map(|f| escape_csv_field(f)).collect();
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Write matches to `out_path` (no parent-dir creation, like upstream).
pub fn write_matches_csv(out_path: &Path, rows: &[MatchRow]) -> Result<(), EntityResolutionError> {
    std::fs::write(out_path, rows_to_csv(rows))
        .map_err(|e| EntityResolutionError::Io(format!("cannot write {}: {e}", out_path.display())))
}

/// Upstream stdout confirmation.
pub fn wrote_message(count: usize, out_path: &Path) -> String {
    format!("Wrote {count} match rows to {}", out_path.display())
}

/// File-level resolve: read both CSVs, match, write output, return row count.
///
/// PARITY: `resolve()`.
#[allow(clippy::too_many_arguments)]
pub fn resolve(
    left_path: &Path,
    left_col: &str,
    right_path: &Path,
    right_col: &str,
    out_path: &Path,
    options: ResolveOptions,
) -> Result<usize, EntityResolutionError> {
    let (_, left_rows) = read_named_csv(left_path, left_col)?;
    let (_, right_rows) = read_named_csv(right_path, right_col)?;
    let matches = resolve_records(&left_rows, left_col, &right_rows, right_col, options);
    write_matches_csv(out_path, &matches)?;
    Ok(matches.len())
}
