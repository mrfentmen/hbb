//! Edit an existing `.xlsx` workbook in place (or to a new file).
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/xlsx_edit.py`
//! @ `a6d60ed` (263 LOC). Upstream uses `openpyxl` (`load_workbook`,
//! typed `ws[coord]` assignment, `insert/delete_rows/cols`, `add_table`,
//! `defined_names`, `hyperlink`, `Comment`, `Protection`, `fullCalcOnLoad`);
//! this port edits the OOXML parts directly with the crate's existing
//! `zip` + `roxmltree` + `chrono` + `serde_json` stack (same approach as
//! `xlsx_to_csv`), so no new dependency was needed and `Cargo.toml` is
//! untouched.
//!
//! Operation order mirrors the script exactly: rename-sheet, copy-sheet,
//! insert/delete rows/cols, set, append, add-table, table-append,
//! define/delete-name, hyperlink, note, clear-note, protect (+unlock),
//! recalc. `--list-tables` short-circuits after rename/copy (upstream
//! returns before `wb.save`, so the file is unchanged) and reports the
//! target sheet's tables.
//!
//! Upstream `infer` mapping (preserved exactly, applied to `--set` only;
//! `--append`/`--table-append` rows keep their JSON types like upstream's
//! `json.loads` + `ws.append`):
//! - leading `=` keeps the formula text verbatim;
//! - `true`/`false` (any case) become booleans;
//! - integers, then floats, then ISO dates (`YYYY-MM-DD`), then ISO
//!   datetimes, else the raw string.
//!
//! DOCUMENTED DIVERGENCES:
//! - Plain insert/delete does not shift merged-cell ranges, chart anchors,
//!   or formula references — identical to upstream (`openpyxl` does not
//!   shift them either; the script prints the same warning and points at
//!   `xlsx_restructure.py` for reference-aware moves).
//! - Strings serialize as inline strings (`t="inlineStr"`) on rewritten
//!   sheets; untouched sheets keep their original bytes and the leftover
//!   `sharedStrings.xml` part is kept (harmless).
//! - Copied sheets drop table objects (`tableParts` is stripped) because
//!   table `displayName`s must stay workbook-unique; cell values are
//!   preserved.
//! - Cell notes serialize as `xl/comments/commentN.xml` without the VML
//!   `legacyDrawing` display artifact; note data round-trips, on-screen
//!   rendering may need a host rewrite.
//! - Hyperlinks set value and target but not the `Hyperlink` cell style
//!   (that needs a styles-font entry); value semantics match upstream.
//! - `--unlock` and date-typed `--set` clone the cell's existing `xf`
//!   entry and flip/add only the protection or number-format fields.
//! - Float rendering mirrors Python `str()`: integral floats keep `.0`
//!   (`1000.0`), small/large magnitudes use padded scientific notation
//!   (`1e-07`, `1e+16`).
//! - Numeric inference trims ASCII whitespace like Python `int()`/`float()`;
//!   bool and date inference do not (upstream compares/uses the raw text).
//! - Errors: upstream prints `{"ok": false, ...}` to stderr and exits 1;
//!   the library returns [`XlsxEditError`] and offers [`error_json`]
//!   for the same shape.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;

use chrono::Timelike;

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

const CT_SHEET: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const CT_TABLE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml";
const CT_COMMENTS: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml";
const CT_STYLES: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";

const REL_WORKSHEET: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
const REL_TABLE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/table";
const REL_COMMENTS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
const REL_STYLES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";

/// Default table style when `--add-table` omits `:STYLE`.
pub const DEFAULT_TABLE_STYLE: &str = "TableStyleMedium9";
/// Comment author used when `--note` omits `|AUTHOR`.
pub const DEFAULT_NOTE_AUTHOR: &str = "xlsx-skill";

/// Typed failure for every edit stage. Messages carry paths, sheet names,
/// and specs only, never file content.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum XlsxEditError {
    /// Input is not a readable zip (upstream: `BadZipFile` from openpyxl).
    #[error("not a valid XLSX file: {0}")]
    NotXlsx(String),
    /// A required OOXML part is missing or malformed.
    #[error("malformed XLSX part {0}: {1}")]
    MalformedPart(String, String),
    /// The workbook declares no sheets at all.
    #[error("workbook has no sheets")]
    NoSheets,
    /// A sheet name or `--sheet` target names no sheet (upstream: `KeyError`).
    #[error("no sheet named '{0}'")]
    SheetNotFound(String),
    /// Rename/copy target name is already taken (upstream: openpyxl error).
    #[error("sheet name '{0}' already exists")]
    SheetExists(String),
    /// `--insert/delete-rows/cols` index or count is unusable.
    #[error("bad row/column index '{0}'")]
    BadIndex(String),
    /// A `OLD:NEW`, `CELL=VALUE`, or `NAME=REF` spec has the wrong shape.
    #[error("bad spec for {0}: '{1}'")]
    BadSpec(String, String),
    /// A cell reference (`B2`) or range (`A1:C9`) is unusable.
    #[error("bad cell reference '{0}'")]
    BadCellRef(String),
    /// A `--append`/`--table-append` payload is not a JSON array of scalars.
    #[error("bad row JSON for {0}: {1}")]
    BadRowJson(String, String),
    /// `--add-table` names an existing table or a bad range.
    #[error("bad table spec '{0}': {1}")]
    BadTable(String, String),
    /// `--table-append` names no table on the target sheet.
    #[error("no table named '{0}' on sheet '{1}'")]
    TableNotFound(String, String),
    /// `--delete-name` names no defined name (upstream: `KeyError`).
    #[error("no defined name '{0}'")]
    NameNotFound(String),
    /// `--set` value parses as a number that OOXML cannot store.
    #[error("bad numeric value '{0}'")]
    BadNumber(String),
    /// Filesystem failure reading the input or writing the output.
    #[error("io error at {0}: {1}")]
    Io(String, String),
}

/// `{"ok": true, "output": ..., "sheet": ..., "changes": [...]}` (upstream
/// stdout on success; key order preserved).
pub fn success_json(output: &str, sheet: &str, changes: &[String]) -> String {
    serde_json::json!({"ok": true, "output": output, "sheet": sheet, "changes": changes})
        .to_string()
}

/// `{"ok": false, "error": ...}` (upstream stderr on failure).
pub fn error_json(err: &XlsxEditError) -> String {
    serde_json::json!({"ok": false, "error": err.to_string()}).to_string()
}

/// `{"ok": true, "sheet": ..., "tables": {name: {ref, style}}}` (upstream
/// stdout for `--list-tables`; key order preserved).
pub fn tables_json(sheet: &str, tables: &[TableInfo]) -> String {
    let mut map = serde_json::Map::new();
    for t in tables {
        map.insert(
            t.name.clone(),
            serde_json::json!({"ref": t.reference, "style": t.style}),
        );
    }
    serde_json::json!({"ok": true, "sheet": sheet, "tables": map}).to_string()
}

// ---------------------------------------------------------------------------
// Pure value inference (upstream `infer`, `--set` only)
// ---------------------------------------------------------------------------

/// The inferred type of a `--set` raw value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InferredValue {
    /// Leading `=`; stored verbatim as the formula.
    Formula(String),
    Bool(bool),
    Int(i64),
    Float(String),
    /// ISO date; serializes with a date number format.
    Date(chrono::NaiveDate),
    /// ISO datetime; serializes with a datetime number format.
    DateTime(chrono::NaiveDateTime),
    Text(String),
}

/// Mirror Python `str(float)`: integral floats keep `.0`, extreme
/// magnitudes use padded scientific notation (`1e-07`, `1e+16`).
fn py_float_str(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    let a = v.abs();
    if !(1e-4..1e16).contains(&a) {
        let s = format!("{v:e}");
        let (mant, exp) = s.split_once('e').unwrap_or((s.as_str(), "0"));
        let (sign, digits) = match exp.strip_prefix('-') {
            Some(d) => ("-", d),
            None => ("+", exp.strip_prefix('+').unwrap_or(exp)),
        };
        let padded = if digits.len() < 2 {
            format!("0{digits}")
        } else {
            digits.to_string()
        };
        return format!("{mant}e{sign}{padded}");
    }
    if v.fract() == 0.0 {
        format!("{v:.1}")
    } else {
        v.to_string()
    }
}

/// Upstream `infer`: formula, bool, int, float, ISO date, ISO datetime,
/// else the raw string. Numeric parsing trims ASCII whitespace like
/// Python `int()`/`float()`; the rest use the raw text.
pub fn infer_value(text: &str) -> Result<InferredValue, XlsxEditError> {
    if text.starts_with('=') {
        return Ok(InferredValue::Formula(text.to_string()));
    }
    let low = text.to_ascii_lowercase();
    if low == "true" {
        return Ok(InferredValue::Bool(true));
    }
    if low == "false" {
        return Ok(InferredValue::Bool(false));
    }
    let trimmed = text.trim();
    // Rust `parse` rejects `_` separators that Python accepts ("1_0");
    // such input falls through to text below.
    if !trimmed.contains('_') {
        if let Ok(n) = trimmed.parse::<i64>() {
            return Ok(InferredValue::Int(n));
        }
    }
    if !trimmed.contains('_') {
        if let Ok(f) = trimmed.parse::<f64>() {
            if !f.is_finite() {
                return Err(XlsxEditError::BadNumber(text.to_string()));
            }
            return Ok(InferredValue::Float(py_float_str(f)));
        }
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return Ok(InferredValue::Date(d));
    }
    if text.len() == 8 {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(text, "%Y%m%d") {
            return Ok(InferredValue::Date(d));
        }
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(text, fmt) {
            return Ok(InferredValue::DateTime(dt));
        }
    }
    Ok(InferredValue::Text(text.to_string()))
}

/// Excel serial for a date/datetime (days since 1899-12-30, fractional
/// time), the same base `openpyxl` uses.
pub fn excel_serial(date: chrono::NaiveDate, secs: u64) -> f64 {
    let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 30).expect("valid base date");
    (date - base).num_days() as f64 + secs as f64 / 86_400.0
}

// ---------------------------------------------------------------------------
// Index, cell, and range addressing
// ---------------------------------------------------------------------------

/// Upstream `parse_idx`: `IDX` or `IDX:N` (split on the first `:`).
/// Index starts at 1; both parts must be positive integers.
pub fn parse_idx(arg: &str) -> Result<(u32, u32), XlsxEditError> {
    let bad = || XlsxEditError::BadIndex(arg.to_string());
    let (idx_s, n_s) = match arg.split_once(':') {
        Some((a, b)) => (a, b),
        None => (arg, "1"),
    };
    let idx: u32 = idx_s.parse().map_err(|_| bad())?;
    let n: u32 = n_s.parse().map_err(|_| bad())?;
    if idx == 0 || n == 0 {
        return Err(bad());
    }
    Ok((idx, n))
}

/// Column letters to a 0-based index (`A` -> 0, `AA` -> 26).
fn col_index(letters: &str) -> Option<u32> {
    if letters.is_empty() || !letters.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut idx: u32 = 0;
    for ch in letters.chars() {
        idx = idx
            .checked_mul(26)?
            .checked_add(ch.to_ascii_uppercase() as u32 - 'A' as u32 + 1)?;
    }
    idx.checked_sub(1)
}

/// 0-based column index to letters (`0` -> `A`).
pub fn col_letter(mut idx: u32) -> String {
    let mut out = Vec::new();
    loop {
        out.push((b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    out.iter().rev().collect()
}

/// Split `B2` into 1-based `(col, row)`. Rejects `$`-absolute refs,
/// missing halves, and row 0.
pub fn split_cell_ref(cell: &str) -> Result<(u32, u32), XlsxEditError> {
    let bad = || XlsxEditError::BadCellRef(cell.to_string());
    if cell.contains('$') {
        return Err(bad());
    }
    let cut = cell
        .find(|c: char| c.is_ascii_digit())
        .ok_or_else(bad)?;
    let (letters, digits) = cell.split_at(cut);
    let col = col_index(letters).ok_or_else(bad)?;
    let row: u32 = digits.parse().map_err(|_| bad())?;
    if row == 0 {
        return Err(bad());
    }
    Ok((col + 1, row))
}

/// Cell reference from 1-based `(col, row)` (`2,1` -> `B1`).
pub fn cell_ref(col: u32, row: u32) -> String {
    format!("{}{row}", col_letter(col.saturating_sub(1)))
}

/// Upstream `range_boundaries`: `A1:C9` (or a single cell) to
/// 1-based `(min_col, min_row, max_col, max_row)`, ordered.
pub fn parse_range(rng: &str) -> Result<(u32, u32, u32, u32), XlsxEditError> {
    let (first, second) = match rng.split_once(':') {
        Some((a, b)) => (a, b),
        None => (rng, rng),
    };
    if second.contains(':') {
        return Err(XlsxEditError::BadCellRef(rng.to_string()));
    }
    let (c1, r1) = split_cell_ref(first)?;
    let (c2, r2) = split_cell_ref(second)?;
    Ok((c1.min(c2), r1.min(r2), c1.max(c2), r1.max(r2)))
}

/// Range tuple back to `A1:C9` form.
pub fn range_string(min_col: u32, min_row: u32, max_col: u32, max_row: u32) -> String {
    format!(
        "{}:{}",
        cell_ref(min_col, min_row),
        cell_ref(max_col, max_row)
    )
}

// ---------------------------------------------------------------------------
// Spec parsers (upstream `arg.split` shapes)
// ---------------------------------------------------------------------------

/// `OLD:NEW` / `SRC:NEW` split on the first `:`; both halves required.
pub fn parse_colon_pair(spec: &str, what: &str) -> Result<(String, String), XlsxEditError> {
    match spec.split_once(':') {
        Some((a, b)) if !a.is_empty() && !b.is_empty() => {
            Ok((a.to_string(), b.to_string()))
        }
        _ => Err(XlsxEditError::BadSpec(what.to_string(), spec.to_string())),
    }
}

/// `CELL=VALUE` split on the first `=`; cell half required (value may be
/// empty, matching upstream).
pub fn parse_assignment(spec: &str, what: &str) -> Result<(String, String), XlsxEditError> {
    match spec.split_once('=') {
        Some((a, b)) if !a.is_empty() => Ok((a.to_string(), b.to_string())),
        _ => Err(XlsxEditError::BadSpec(what.to_string(), spec.to_string())),
    }
}

/// Parsed `--add-table NAME:RANGE[:STYLE]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableSpec {
    pub name: String,
    pub reference: String,
    pub style: String,
}

/// Upstream `add_table`: `NAME:RANGE` needs 3+ colon parts; the range is
/// `parts[1]:parts[2]` and any extra tail is dropped except `parts[3]`.
pub fn parse_table_spec(spec: &str) -> Result<TableSpec, XlsxEditError> {
    let parts: Vec<&str> = spec.split(':').collect();
    if parts.len() < 3 || parts[0].is_empty() {
        return Err(XlsxEditError::BadTable(
            spec.to_string(),
            "needs NAME:RANGE like Sales:A1:C9".to_string(),
        ));
    }
    let reference = format!("{}:{}", parts[1], parts[2]);
    parse_range(&reference).map_err(|e| XlsxEditError::BadTable(spec.to_string(), e.to_string()))?;
    Ok(TableSpec {
        name: parts[0].to_string(),
        reference,
        style: if parts.len() > 3 && !parts[3].is_empty() {
            parts[3].to_string()
        } else {
            DEFAULT_TABLE_STYLE.to_string()
        },
    })
}

/// Parsed `--hyperlink CELL=URL[|TEXT]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyperlinkSpec {
    pub cell: String,
    pub url: String,
    pub text: String,
}

pub fn parse_hyperlink_spec(spec: &str) -> Result<HyperlinkSpec, XlsxEditError> {
    let (cell, rest) = parse_assignment(spec, "--hyperlink")?;
    split_cell_ref(&cell).map_err(|_| XlsxEditError::BadSpec("--hyperlink".into(), spec.into()))?;
    let (url, text) = match rest.split_once('|') {
        Some((u, t)) => (u, t),
        None => (rest.as_str(), ""),
    };
    if url.is_empty() {
        return Err(XlsxEditError::BadSpec("--hyperlink".into(), spec.into()));
    }
    Ok(HyperlinkSpec {
        cell,
        url: url.to_string(),
        text: text.to_string(),
    })
}

/// Parsed `--note CELL=TEXT[|AUTHOR]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSpec {
    pub cell: String,
    pub text: String,
    pub author: String,
}

pub fn parse_note_spec(spec: &str) -> Result<NoteSpec, XlsxEditError> {
    let (cell, rest) = parse_assignment(spec, "--note")?;
    split_cell_ref(&cell).map_err(|_| XlsxEditError::BadSpec("--note".into(), spec.into()))?;
    let (text, author) = match rest.split_once('|') {
        Some((t, a)) => (t, a),
        None => (rest.as_str(), DEFAULT_NOTE_AUTHOR),
    };
    Ok(NoteSpec {
        cell,
        text: text.to_string(),
        author: if author.is_empty() {
            DEFAULT_NOTE_AUTHOR.to_string()
        } else {
            author.to_string()
        },
    })
}

/// Legacy Excel sheet-protection password hash (the algorithm `openpyxl`
/// applies on save). Lower 15 bits rotated per character, then length,
/// then the `0xCE4B` salt; uppercase hex.
pub fn hash_sheet_password(password: &str) -> String {
    let chars: Vec<char> = password.chars().collect();
    let mut h: u32 = 0;
    for c in chars.iter().rev() {
        h = (((h >> 14) & 1) | ((h << 1) & 0x7FFF)) ^ *c as u32;
    }
    h = (((h >> 14) & 1) | ((h << 1) & 0x7FFF)) ^ chars.len() as u32;
    h ^= 0xCE4B;
    format!("{:04X}", h & 0xFFFF)
}

// ---------------------------------------------------------------------------
// Edit plan (upstream CLI flag groups, applied in script order)
// ---------------------------------------------------------------------------

/// One `--table-append NAME=ROWJSON` entry: name plus raw JSON payload.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableAppend {
    pub name: String,
    pub row_json: String,
}

/// All edits for one run, in the script's application order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EditPlan {
    /// Target sheet name, or `None` for the active sheet.
    pub sheet: Option<String>,
    pub renames: Vec<(String, String)>,
    pub copies: Vec<(String, String)>,
    pub insert_rows: Vec<(u32, u32)>,
    pub delete_rows: Vec<(u32, u32)>,
    pub insert_cols: Vec<(u32, u32)>,
    pub delete_cols: Vec<(u32, u32)>,
    pub sets: Vec<(String, String)>,
    pub appends: Vec<String>,
    pub add_tables: Vec<TableSpec>,
    pub table_appends: Vec<TableAppend>,
    /// `--list-tables`: report and stop before structural edits.
    pub list_tables: bool,
    pub define_names: Vec<(String, String)>,
    pub delete_names: Vec<String>,
    pub hyperlinks: Vec<HyperlinkSpec>,
    pub notes: Vec<NoteSpec>,
    pub clear_notes: Vec<String>,
    /// `--protect [PASSWORD]`: `Some(password)` (empty = no password).
    pub protect: Option<String>,
    pub unlocks: Vec<String>,
    /// `--recalc`: set `fullCalcOnLoad`.
    pub recalc: bool,
}

/// One native table on the target sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableInfo {
    pub name: String,
    pub reference: String,
    pub style: Option<String>,
}

/// Outcome of [`apply_bytes`]: the sheet title, the upstream `changes`
/// strings, the rewritten workbook (absent for `--list-tables`, which
/// upstream reports without saving), and the table listing for
/// `--list-tables`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditOutcome {
    pub sheet: String,
    pub changes: Vec<String>,
    pub xlsx: Option<Vec<u8>>,
    pub tables: Option<Vec<TableInfo>>,
}

// ---------------------------------------------------------------------------
// XML helpers
// ---------------------------------------------------------------------------

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn replace_first(hay: &str, from: &str, to: &str) -> Option<String> {
    let pos = hay.find(from)?;
    let mut out = String::with_capacity(hay.len());
    out.push_str(&hay[..pos]);
    out.push_str(to);
    out.push_str(&hay[pos + from.len()..]);
    Some(out)
}

fn replace_block(xml: &str, open: &str, close: &str, replacement: &str) -> Option<String> {
    let start = xml.find(open)?;
    let after_open = xml[start..].find('>')? + start + 1;
    let end = xml[after_open..].find(close)? + after_open + close.len();
    let mut out = String::with_capacity(xml.len());
    out.push_str(&xml[..start]);
    out.push_str(replacement);
    out.push_str(&xml[end..]);
    Some(out)
}

fn insert_before(xml: &str, anchor: &str, snippet: &str) -> Option<String> {
    replace_first(xml, anchor, &format!("{snippet}{anchor}"))
}

fn occurrences(hay: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    hay.match_indices(needle).count()
}

// ---------------------------------------------------------------------------
// In-memory cell model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum CellData {
    Empty,
    Text(String),
    Number(String),
    Bool(bool),
    Error(String),
    Formula { expr: String, cached_t: String, cached: String },
}

#[derive(Debug, Clone, PartialEq)]
struct Cell {
    value: CellData,
    style: Option<u32>,
    unlocked: bool,
}

impl Cell {
    fn empty() -> Self {
        Self {
            value: CellData::Empty,
            style: None,
            unlocked: false,
        }
    }
}

fn json_to_cell(v: &serde_json::Value) -> Result<CellData, String> {
    match v {
        serde_json::Value::Null => Ok(CellData::Empty),
        serde_json::Value::Bool(b) => Ok(CellData::Bool(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(CellData::Number(i.to_string()))
            } else if let Some(u) = n.as_u64() {
                Ok(CellData::Number(u.to_string()))
            } else if let Some(f) = n.as_f64() {
                Ok(CellData::Number(py_float_str(f)))
            } else {
                Err("number out of range".to_string())
            }
        }
        serde_json::Value::String(s) => Ok(CellData::Text(s.clone())),
        other => Err(format!("unsupported value {other}")),
    }
}

fn inferred_to_cell(v: InferredValue) -> CellData {
    match v {
        InferredValue::Formula(f) => CellData::Formula {
            expr: f.trim_start_matches('=').to_string(),
            cached_t: String::new(),
            cached: String::new(),
        },
        InferredValue::Bool(b) => CellData::Bool(b),
        InferredValue::Int(n) => CellData::Number(n.to_string()),
        InferredValue::Float(s) => CellData::Number(s),
        // Dates serialize as serials; the date style index is attached
        // by the caller (needs styles access).
        InferredValue::Date(d) => {
            CellData::Number(py_float_str(excel_serial(d, 0)))
        }
        InferredValue::DateTime(dt) => CellData::Number(py_float_str(excel_serial(
            dt.date(),
            dt.time().num_seconds_from_midnight() as u64,
        ))),
    }
}

// ---------------------------------------------------------------------------
// Workbook image: zip entries plus parsed workbook-level facts
// ---------------------------------------------------------------------------

struct SheetDir {
    name: String,
    rid: String,
    sheet_id: u32,
}

struct WorkbookImage {
    files: Vec<(String, Vec<u8>)>,
}

impl WorkbookImage {
    fn load(xlsx: &[u8]) -> Result<Self, XlsxEditError> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(xlsx))
            .map_err(|e| XlsxEditError::NotXlsx(e.to_string()))?;
        let mut files = Vec::new();
        for i in 0..zip.len() {
            let mut f = zip
                .by_index(i)
                .map_err(|e| XlsxEditError::NotXlsx(e.to_string()))?;
            if f.is_dir() {
                continue;
            }
            let name = f.name().to_string();
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)
                .map_err(|e| XlsxEditError::MalformedPart(name.clone(), e.to_string()))?;
            files.push((name, buf));
        }
        let img = Self { files };
        if img.get("xl/workbook.xml").is_none() {
            return Err(XlsxEditError::NotXlsx("missing xl/workbook.xml".to_string()));
        }
        Ok(img)
    }

    fn get(&self, name: &str) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, b)| b.as_slice())
    }

    fn get_str(&self, name: &str) -> Result<String, XlsxEditError> {
        let bytes = self
            .get(name)
            .ok_or_else(|| XlsxEditError::MalformedPart(name.to_string(), "part missing".into()))?;
        String::from_utf8(bytes.to_vec())
            .map_err(|e| XlsxEditError::MalformedPart(name.to_string(), e.to_string()))
    }

    fn set(&mut self, name: &str, bytes: Vec<u8>) {
        match self.files.iter_mut().find(|(n, _)| n == name) {
            Some((_, b)) => *b = bytes,
            None => self.files.push((name.to_string(), bytes)),
        }
    }

    fn to_bytes(&self) -> Result<Vec<u8>, XlsxEditError> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, bytes) in &self.files {
                w.start_file(name, opts)
                    .map_err(|e| XlsxEditError::Io(name.clone(), e.to_string()))?;
                w.write_all(bytes)
                    .map_err(|e| XlsxEditError::Io(name.clone(), e.to_string()))?;
            }
            w.finish()
                .map_err(|e| XlsxEditError::Io("xlsx".to_string(), e.to_string()))?;
        }
        Ok(buf.into_inner())
    }
}

fn sheet_entries(workbook_xml: &str) -> Result<Vec<SheetDir>, XlsxEditError> {
    let doc = roxmltree::Document::parse(workbook_xml)
        .map_err(|e| XlsxEditError::MalformedPart("xl/workbook.xml".into(), e.to_string()))?;
    let mut out = Vec::new();
    for n in doc.descendants().filter(|n| {
        n.is_element() && n.tag_name().namespace() == Some(NS_S) && n.tag_name().name() == "sheet"
    }) {
        out.push(SheetDir {
            name: n.attribute("name").unwrap_or("Sheet").to_string(),
            rid: n.attribute((NS_R, "id")).unwrap_or("").to_string(),
            sheet_id: n
                .attribute("sheetId")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
        });
    }
    Ok(out)
}

fn active_tab(workbook_xml: &str) -> usize {
    roxmltree::Document::parse(workbook_xml)
        .ok()
        .and_then(|doc| {
            doc.descendants()
                .find(|n| {
                    n.is_element()
                        && n.tag_name().namespace() == Some(NS_S)
                        && n.tag_name().name() == "workbookView"
                })
                .and_then(|n| n.attribute("activeTab"))
                .and_then(|v| v.parse::<usize>().ok())
        })
        .unwrap_or(0)
}

fn parse_rels(rels_xml: &str) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    let Ok(doc) = roxmltree::Document::parse(rels_xml) else {
        return out;
    };
    for rel in doc.descendants().filter(|n| {
        n.is_element() && n.tag_name().name() == "Relationship"
    }) {
        if let (Some(id), Some(target), Some(kind)) = (
            rel.attribute("Id"),
            rel.attribute("Target"),
            rel.attribute("Type"),
        ) {
            out.insert(
                id.to_string(),
                (kind.to_string(), target.to_string()),
            );
        }
    }
    out
}

fn next_rid(rels_xml: &str) -> String {
    let mut max = 0u32;
    if let Ok(doc) = roxmltree::Document::parse(rels_xml) {
        for rel in doc.descendants().filter(|n| {
            n.is_element() && n.tag_name().name() == "Relationship"
        }) {
            if let Some(id) = rel.attribute("Id") {
                let num = id.trim_start_matches("rId").parse::<u32>().unwrap_or(0);
                max = max.max(num);
            }
        }
    }
    format!("rId{}", max + 1)
}

fn sheet_part_for(
    sheet: &SheetDir,
    rels: &HashMap<String, (String, String)>,
    index: usize,
) -> String {
    match rels.get(&sheet.rid) {
        Some((_, target)) => {
            let t = target.trim_start_matches('/');
            if t.starts_with("xl/") {
                t.to_string()
            } else {
                format!("xl/{t}")
            }
        }
        None => format!("xl/worksheets/sheet{}.xml", index + 1),
    }
}

fn sheet_rels_name(sheet_part: &str) -> String {
    match sheet_part.rfind('/') {
        Some(pos) => format!(
            "{}/_rels/{}.rels",
            &sheet_part[..pos],
            &sheet_part[pos + 1..]
        ),
        None => format!("_rels/{sheet_part}.rels"),
    }
}

fn shared_strings(img: &WorkbookImage) -> Vec<String> {
    let Some(bytes) = img.get("xl/sharedStrings.xml") else {
        return Vec::new();
    };
    let Ok(text) = String::from_utf8(bytes.to_vec()) else {
        return Vec::new();
    };
    let Ok(doc) = roxmltree::Document::parse(&text) else {
        return Vec::new();
    };
    doc.descendants()
        .filter(|n| {
            n.is_element()
                && n.tag_name().namespace() == Some(NS_S)
                && n.tag_name().name() == "si"
        })
        .map(|si| {
            si.descendants()
                .filter(|n| {
                    n.is_element()
                        && n.tag_name().namespace() == Some(NS_S)
                        && n.tag_name().name() == "t"
                })
                .filter_map(|t| t.text())
                .collect::<String>()
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Sheet cell load / save (sheetData block surgery preserves the rest)
// ---------------------------------------------------------------------------

fn load_cells(sheet_xml: &str, shared: &[String]) -> Result<HashMap<(u32, u32), Cell>, XlsxEditError> {
    let doc = roxmltree::Document::parse(sheet_xml)
        .map_err(|e| XlsxEditError::MalformedPart("worksheet".into(), e.to_string()))?;
    let mut cells = HashMap::new();
    for c in doc.descendants().filter(|n| {
        n.is_element() && n.tag_name().namespace() == Some(NS_S) && n.tag_name().name() == "c"
    }) {
        let Some(r) = c.attribute("r") else { continue };
        let Ok((col, row)) = split_cell_ref(r) else {
            continue;
        };
        let t = c.attribute("t").unwrap_or("");
        let style = c.attribute("s").and_then(|v| v.parse::<u32>().ok());
        let f = c
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "f")
            .and_then(|f| f.text())
            .unwrap_or("")
            .to_string();
        let has_f = c
            .children()
            .any(|n| n.is_element() && n.tag_name().name() == "f");
        let v = c
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "v")
            .and_then(|x| x.text())
            .unwrap_or("")
            .to_string();
        let value = if has_f {
            CellData::Formula {
                expr: f,
                cached_t: if t == "str" { "str".to_string() } else { String::new() },
                cached: v,
            }
        } else {
            match t {
                "s" => v
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| shared.get(i).cloned())
                    .map_or(CellData::Empty, CellData::Text),
                "inlineStr" => CellData::Text(
                    c.descendants()
                        .filter(|n| {
                            n.is_element()
                                && n.tag_name().namespace() == Some(NS_S)
                                && n.tag_name().name() == "t"
                        })
                        .filter_map(|t| t.text())
                        .collect::<String>(),
                ),
                "b" => CellData::Bool(matches!(v.trim(), "1" | "true" | "TRUE")),
                "e" => CellData::Error(v),
                "str" => {
                    if v.is_empty() {
                        CellData::Empty
                    } else {
                        CellData::Text(v)
                    }
                }
                _ => {
                    if v.is_empty() {
                        CellData::Empty
                    } else {
                        CellData::Number(v)
                    }
                }
            }
        };
        if !matches!(value, CellData::Empty) {
            cells.insert(
                (col, row),
                Cell {
                    value,
                    style,
                    unlocked: false,
                },
            );
        }
    }
    Ok(cells)
}

fn cell_xml(r: &str, cell: &Cell) -> String {
    let s = cell
        .style
        .map(|i| format!(" s=\"{i}\""))
        .unwrap_or_default();
    match &cell.value {
        CellData::Empty => {
            // Unlocked (or explicitly styled) blanks still serialize so the
            // protection flag survives, like `openpyxl`'s `<c s=.../>`.
            if cell.unlocked || cell.style.is_some() {
                format!("<c r=\"{r}\"{s}/>")
            } else {
                String::new()
            }
        }
        CellData::Text(t) => format!(
            "<c r=\"{r}\" t=\"inlineStr\"{s}><is><t>{}</t></is></c>",
            esc(t)
        ),
        CellData::Number(n) => format!("<c r=\"{r}\"{s}><v>{}</v></c>", esc(n)),
        CellData::Bool(b) => format!(
            "<c r=\"{r}\" t=\"b\"{s}><v>{}</v></c>",
            if *b { "1" } else { "0" }
        ),
        CellData::Error(e) => format!("<c r=\"{r}\" t=\"e\"{s}><v>{}</v></c>", esc(e)),
        CellData::Formula { expr, cached_t, cached } => {
            let t = if cached_t == "str" { " t=\"str\"" } else { "" };
            let v = if cached.is_empty() {
                String::new()
            } else {
                format!("<v>{}</v>", esc(cached))
            };
            format!("<c r=\"{r}\"{t}{s}><f>{}</f>{v}</c>", esc(expr))
        }
    }
}

fn render_sheet_data(cells: &HashMap<(u32, u32), Cell>) -> String {
    let mut by_row: HashMap<u32, Vec<(u32, &Cell)>> = HashMap::new();
    for ((col, row), cell) in cells {
        let keep = !matches!(cell.value, CellData::Empty)
            || cell.unlocked
            || cell.style.is_some();
        if !keep {
            continue;
        }
        by_row.entry(*row).or_default().push((*col, cell));
    }
    let mut rows: Vec<u32> = by_row.keys().copied().collect();
    rows.sort_unstable();
    let mut out = String::from("<sheetData>");
    for row in rows {
        let mut cols = by_row.remove(&row).unwrap_or_default();
        cols.sort_by_key(|(c, _)| *c);
        out.push_str(&format!("<row r=\"{row}\">"));
        for (col, cell) in cols {
            out.push_str(&cell_xml(&cell_ref(col, row), cell));
        }
        out.push_str("</row>");
    }
    out.push_str("</sheetData>");
    out
}

fn replace_sheet_data(xml: &str, new_block: &str) -> Result<String, XlsxEditError> {
    // Normal case: a single <sheetData>...</sheetData> element.
    if let Some(start) = xml.find("<sheetData") {
        let tag_end = xml[start..]
            .find('>')
            .map(|i| start + i + 1)
            .ok_or_else(|| XlsxEditError::MalformedPart("worksheet".into(), "bad sheetData".into()))?;
        let tag = &xml[start..tag_end];
        if tag.ends_with("/>") {
            let mut out = String::with_capacity(xml.len() + new_block.len());
            out.push_str(&xml[..start]);
            out.push_str(new_block);
            out.push_str(&xml[tag_end..]);
            return Ok(out);
        }
        return replace_block(xml, "<sheetData", "</sheetData>", new_block).ok_or_else(|| {
            XlsxEditError::MalformedPart("worksheet".into(), "bad sheetData".into())
        });
    }
    insert_before(xml, "</worksheet>", new_block).ok_or_else(|| {
        XlsxEditError::MalformedPart("worksheet".into(), "no worksheet root".into())
    })
}

fn max_row(cells: &HashMap<(u32, u32), Cell>) -> u32 {
    cells.keys().map(|(_, r)| *r).max().unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Table parts
// ---------------------------------------------------------------------------

fn table_part_xml(id: u32, name: &str, reference: &str, style: &str) -> String {
    format!(
        "<table xmlns=\"{NS_S}\" id=\"{id}\" name=\"{name}\" displayName=\"{name}\" ref=\"{reference}\"><autoFilter ref=\"{reference}\"/><tableStyleInfo name=\"{style}\" showRowStripes=\"1\"/></table>",
        name = esc(name),
        reference = esc(reference),
        style = esc(style),
    )
}

fn parse_table_part(xml: &str) -> Option<(String, String, Option<String>)> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let t = doc.descendants().find(|n| {
        n.is_element() && n.tag_name().namespace() == Some(NS_S) && n.tag_name().name() == "table"
    })?;
    let name = t
        .attribute("displayName")
        .or_else(|| t.attribute("name"))?
        .to_string();
    let reference = t.attribute("ref")?.to_string();
    let style = doc
        .descendants()
        .find(|n| {
            n.is_element()
                && n.tag_name().namespace() == Some(NS_S)
                && n.tag_name().name() == "tableStyleInfo"
        })
        .and_then(|n| n.attribute("name"))
        .map(str::to_string);
    Some((name, reference, style))
}

fn max_table_id(img: &WorkbookImage) -> u32 {
    let mut max = 0u32;
    for (name, bytes) in &img.files {
        if !(name.starts_with("xl/tables/table") && name.ends_with(".xml")) {
            continue;
        }
        if let Ok(text) = String::from_utf8(bytes.clone()) {
            if let Ok(doc) = roxmltree::Document::parse(&text) {
                for t in doc.descendants().filter(|n| {
                    n.is_element()
                        && n.tag_name().namespace() == Some(NS_S)
                        && n.tag_name().name() == "table"
                }) {
                    if let Some(id) = t.attribute("id").and_then(|v| v.parse::<u32>().ok()) {
                        max = max.max(id);
                    }
                }
            }
        }
    }
    max.max(1)
}

struct SheetTables {
    /// (r:id, part name, display name, ref, style)
    items: Vec<(String, String, String, String, Option<String>)>,
}

fn load_sheet_tables(
    img: &WorkbookImage,
    sheet_xml: &str,
    rels: &HashMap<String, (String, String)>,
) -> SheetTables {
    let mut items = Vec::new();
    let Ok(doc) = roxmltree::Document::parse(sheet_xml) else {
        return SheetTables { items };
    };
    for part in doc.descendants().filter(|n| {
        n.is_element()
            && n.tag_name().namespace() == Some(NS_S)
            && n.tag_name().name() == "tablePart"
    }) {
        let rid = part.attribute((NS_R, "id")).unwrap_or("").to_string();
        let part_name = rels
            .get(&rid)
            .map(|(_, t)| {
                let s = t.trim_start_matches('/');
                if s.starts_with("xl/") {
                    s.to_string()
                } else {
                    format!("xl/{s}")
                }
            })
            .unwrap_or_default();
        if part_name.is_empty() {
            continue;
        }
        if let Some(bytes) = img.get(&part_name) {
            if let Ok(text) = String::from_utf8(bytes.to_vec()) {
                if let Some((name, reference, style)) = parse_table_part(&text) {
                    items.push((rid, part_name, name, reference, style));
                }
            }
        }
    }
    SheetTables { items }
}

// ---------------------------------------------------------------------------
// Styles helpers (unlock + date formats clone an existing xf)
// ---------------------------------------------------------------------------

const MINIMAL_STYLES: &str = "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"1\"><fill><patternFill patternType=\"none\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs></styleSheet>";

/// Split the top-level `<xf ...>...</xf>` / `<xf .../>` elements of the
/// first `<cellXfs>` block. Returns (prefix, elements, suffix) for rebuild.
fn split_cell_xfs(styles: &str) -> Option<(String, Vec<String>, String)> {
    let start = styles.find("<cellXfs")?;
    let inner_start = styles[start..].find('>')? + start + 1;
    let end = styles[inner_start..].find("</cellXfs>")? + inner_start;
    let inner = &styles[inner_start..end];
    let mut els = Vec::new();
    let mut pos = 0;
    while let Some(rel) = inner[pos..].find("<xf") {
        let abs = pos + rel;
        let tag_end = inner[abs..].find('>')? + abs + 1;
        let tag = &inner[abs..tag_end];
        let close = if tag.ends_with("/>") {
            tag_end
        } else {
            inner[tag_end..].find("</xf>")? + tag_end + "</xf>".len()
        };
        els.push(inner[abs..close].to_string());
        pos = close;
    }
    Some((
        styles[..inner_start].to_string(),
        els,
        styles[end..].to_string(),
    ))
}

fn rebuild_cell_xfs(prefix: &str, els: &[String], suffix: &str, count: usize) -> String {
    // Only the trailing `<cellXfs ...>` open tag is touched; sibling
    // `count` attributes (fonts, fills, borders) must keep their values.
    let mut pre = prefix.to_string();
    if let Some(s) = pre.rfind("<cellXfs") {
        let gt = pre[s..].find('>').map(|i| s + i).unwrap_or(pre.len());
        let mut tag = pre[s..gt].to_string();
        if let Some(cs) = tag.find("count=\"") {
            let vs = cs + "count=\"".len();
            if let Some(ve) = tag[vs..].find('"') {
                tag.replace_range(vs..vs + ve, &count.to_string());
            }
        } else {
            tag.push_str(&format!(" count=\"{count}\""));
        }
        pre.replace_range(s..gt, &tag);
    }
    format!("{pre}{}{suffix}", els.concat())
}

/// Clone an existing `xf` (the cell's own, else the default first) with
/// `applyProtection="1"` and `locked="0"`. Returns new styles + xf index.
fn add_unlocked_xf(styles: &str, style: Option<u32>) -> Result<(String, u32), XlsxEditError> {
    let (prefix, mut els, suffix) = split_cell_xfs(styles).ok_or_else(|| {
        XlsxEditError::MalformedPart("xl/styles.xml".into(), "no cellXfs".into())
    })?;
    if els.is_empty() {
        return Err(XlsxEditError::MalformedPart(
            "xl/styles.xml".into(),
            "empty cellXfs".into(),
        ));
    }
    let base = els
        .get(style.unwrap_or(0) as usize)
        .unwrap_or(&els[0])
        .clone();
    let with_apply = if base.contains("applyProtection") {
        base
    } else if base.ends_with("/>") {
        base.replacen("/>", " applyProtection=\"1\"/>", 1)
    } else {
        match base.find('>') {
            Some(i) => format!("{} applyProtection=\"1\"{}", &base[..i], &base[i..]),
            None => base,
        }
    };
    let unlocked = if with_apply.contains("<protection") {
        // Replace any existing protection child with locked="0".
        let start = with_apply.find("<protection").expect("checked above");
        let tag_end = with_apply[start..].find('>').map(|i| start + i + 1).expect("valid tag");
        let tag = &with_apply[start..tag_end];
        let end = if tag.ends_with("/>") {
            tag_end
        } else {
            with_apply[tag_end..]
                .find("</protection>")
                .map(|i| tag_end + i + "</protection>".len())
                .unwrap_or(tag_end)
        };
        format!(
            "{}<protection locked=\"0\"/>{}",
            &with_apply[..start],
            &with_apply[end..]
        )
    } else if with_apply.ends_with("/>") {
        with_apply.replacen("/>", "><protection locked=\"0\"/></xf>", 1)
    } else {
        match with_apply.rfind("</xf>") {
            Some(i) => format!(
                "{}<protection locked=\"0\"/>{}",
                &with_apply[..i],
                &with_apply[i..]
            ),
            None => with_apply,
        }
    };
    els.push(unlocked);
    let idx = (els.len() - 1) as u32;
    Ok((rebuild_cell_xfs(&prefix, &els, &suffix, els.len()), idx))
}

/// Append a custom `numFmt` (reusing the block when one exists) and
/// return the updated styles.
fn insert_num_fmt(styles: &str, want_id: u32, code: &str) -> String {
    let mut out = styles.to_string();
    let fmt = format!("<numFmt numFmtId=\"{want_id}\" formatCode=\"{code}\"/>");
    if out.contains(&fmt) || out.contains(&format!("numFmtId=\"{want_id}\"")) {
        return out;
    }
    if let Some(start) = out.find("<numFmts") {
        let tag_end = out[start..]
            .find('>')
            .map(|i| start + i + 1)
            .unwrap_or(out.len());
        let tag = out[start..tag_end].to_string();
        out.replace_range(start..tag_end, &bump_count(&tag));
        if let Some(close) = out.find("</numFmts>") {
            out.insert_str(close, &fmt);
        }
        return out;
    }
    let block = format!("<numFmts count=\"1\">{fmt}</numFmts>");
    if let Some(pos) = out.find("<fonts") {
        out.insert_str(pos, &block);
    } else if let Some(pos) = out.find('>') {
        out.insert_str(pos + 1, &block);
    }
    out
}

/// Bump `count="N"` in an opening tag, adding it when absent.
fn bump_count(tag: &str) -> String {
    if let Some(s) = tag.find("count=\"") {
        let vs = s + "count=\"".len();
        if let Some(ve) = tag[vs..].find('"') {
            let n: u32 = tag[vs..vs + ve].parse().unwrap_or(0);
            let mut t = tag.to_string();
            t.replace_range(vs..vs + ve, &n.saturating_add(1).to_string());
            return t;
        }
    }
    tag.replacen('>', " count=\"1\">", 1)
}

/// Ensure a date (or datetime) number format + xf exist. Returns new
/// styles plus the xf index. Custom ids start at 164.
fn add_date_xf(styles: &str, datetime: bool) -> Result<(String, u32), XlsxEditError> {
    let code = if datetime {
        "yyyy-mm-dd h:mm:ss"
    } else {
        "yyyy-mm-dd"
    };
    let want_id = if datetime { 165u32 } else { 164u32 };
    // Reuse an existing xf with the same numFmtId when present.
    if let Some((prefix, els, suffix)) = split_cell_xfs(styles) {
        for (i, el) in els.iter().enumerate() {
            if el.contains(&format!("numFmtId=\"{want_id}\"")) {
                return Ok((styles.to_string(), i as u32));
            }
        }
        let _ = (prefix, suffix);
    }
    let mut out = insert_num_fmt(styles, want_id, code);
    let (prefix, mut els, suffix) = split_cell_xfs(&out).ok_or_else(|| {
        XlsxEditError::MalformedPart("xl/styles.xml".into(), "no cellXfs".into())
    })?;
    if els.is_empty() {
        return Err(XlsxEditError::MalformedPart(
            "xl/styles.xml".into(),
            "empty cellXfs".into(),
        ));
    }
    let base = els[0].clone();
    let xf = if base.ends_with("/>") {
        base.replacen(
            "/>",
            &format!(" numFmtId=\"{want_id}\" applyNumberFormat=\"1\"/>"),
            1,
        )
    } else {
        match base.find('>') {
            Some(i) => format!(
                "{} numFmtId=\"{want_id}\" applyNumberFormat=\"1\"{}",
                &base[..i],
                &base[i..]
            ),
            None => base,
        }
    };
    els.push(xf);
    let idx = (els.len() - 1) as u32;
    Ok((rebuild_cell_xfs(&prefix, &els, &suffix, els.len()), idx))
}

fn ensure_styles(img: &mut WorkbookImage) -> Result<(), XlsxEditError> {
    if img.get("xl/styles.xml").is_some() {
        return Ok(());
    }
    img.set("xl/styles.xml", MINIMAL_STYLES.as_bytes().to_vec());
    // Wire the workbook rel + content type.
    let rels = img.get_str("xl/_rels/workbook.xml.rels")?;
    let rid = next_rid(&rels);
    let rel = format!("<Relationship Id=\"{rid}\" Type=\"{REL_STYLES}\" Target=\"styles.xml\"/>");
    let rels2 = insert_before(&rels, "</Relationships>", &rel).ok_or_else(|| {
        XlsxEditError::MalformedPart("workbook rels".into(), "no root".into())
    })?;
    img.set("xl/_rels/workbook.xml.rels", rels2.into_bytes());
    let ct = img.get_str("[Content_Types].xml")?;
    let ov = format!("<Override PartName=\"/xl/styles.xml\" ContentType=\"{CT_STYLES}\"/>");
    let ct2 = insert_before(&ct, "</Types>", &ov).ok_or_else(|| {
        XlsxEditError::MalformedPart("[Content_Types].xml".into(), "no root".into())
    })?;
    img.set("[Content_Types].xml", ct2.into_bytes());
    Ok(())
}

// ---------------------------------------------------------------------------
// Executor
// ---------------------------------------------------------------------------

fn shift_cells(
    cells: &mut HashMap<(u32, u32), Cell>,
    axis_rows: bool,
    at: u32,
    n: u32,
    insert: bool,
) {
    let mut next = HashMap::new();
    for ((col, row), cell) in cells.drain() {
        let pos = if axis_rows { row } else { col };
        let other = if axis_rows { col } else { row };
        let mapped = if insert {
            if pos >= at { pos + n } else { pos }
        } else if pos < at {
            pos
        } else if pos < at + n {
            continue;
        } else {
            pos - n
        };
        if mapped == 0 {
            continue;
        }
        let key = if axis_rows { (other, mapped) } else { (mapped, other) };
        next.insert(key, cell);
    }
    *cells = next;
}

/// Shift single-cell references (`D1`) with an insert/delete. Multi-cell
/// constructs (merges, tables, formula text) are intentionally left alone,
/// matching upstream.
fn shift_ref(r: &str, axis_rows: bool, at: u32, n: u32, insert: bool) -> Option<String> {
    let (col, row) = split_cell_ref(r).ok()?;
    let pos = if axis_rows { row } else { col };
    let moved = if insert {
        if pos >= at { pos + n } else { pos }
    } else if pos < at {
        return None;
    } else if pos < at + n {
        return None;
    } else {
        pos - n
    };
    if moved == 0 {
        return None;
    }
    Some(if axis_rows {
        cell_ref(col, moved)
    } else {
        cell_ref(moved, row)
    })
}

/// Apply one plan to in-memory XLSX bytes (pure seam; no filesystem).
pub fn apply_bytes(xlsx: &[u8], plan: &EditPlan) -> Result<EditOutcome, XlsxEditError> {
    let mut img = WorkbookImage::load(xlsx)?;
    let mut changes: Vec<String> = Vec::new();

    // --- rename / copy (also run before --list-tables, then discarded) ---
    let mut wb_xml = img.get_str("xl/workbook.xml")?;
    let mut entries = sheet_entries(&wb_xml)?;
    if entries.is_empty() {
        return Err(XlsxEditError::NoSheets);
    }
    let wb_rels_name = "xl/_rels/workbook.xml.rels".to_string();
    let mut wb_rels = img.get_str(&wb_rels_name)?;

    for (old, new) in &plan.renames {
        let pos = entries.iter().position(|s| &s.name == old).ok_or_else(|| {
            XlsxEditError::SheetNotFound(old.clone())
        })?;
        if entries.iter().any(|s| &s.name == new) {
            return Err(XlsxEditError::SheetExists(new.clone()));
        }
        let needle = format!("name=\"{}\"", esc(old));
        let block_start = wb_xml.find("<sheets").ok_or_else(|| {
            XlsxEditError::MalformedPart("xl/workbook.xml".into(), "no sheets".into())
        })?;
        let block_end = wb_xml.find("</sheets>").ok_or_else(|| {
            XlsxEditError::MalformedPart("xl/workbook.xml".into(), "no sheets".into())
        })? + "</sheets>".len();
        let in_block = occurrences(&wb_xml[block_start..block_end], &needle);
        if in_block != 1 {
            return Err(XlsxEditError::MalformedPart(
                "xl/workbook.xml".into(),
                format!("sheet name {old} is ambiguous"),
            ));
        }
        wb_xml = replace_first(&wb_xml, &needle, &format!("name=\"{}\"", esc(new)))
            .expect("needle found above");
        entries[pos].name = new.clone();
        changes.push(format!("rename {old}->{new}"));
    }
    img.set("xl/workbook.xml", wb_xml.clone());

    for (src, new) in &plan.copies {
        let pos = entries.iter().position(|s| &s.name == src).ok_or_else(|| {
            XlsxEditError::SheetNotFound(src.clone())
        })?;
        if entries.iter().any(|s| &s.name == new) {
            return Err(XlsxEditError::SheetExists(new.clone()));
        }
        let rels_map = parse_rels(&wb_rels);
        let src_part = sheet_part_for(&entries[pos], &rels_map, pos);
        let src_xml = img.get_str(&src_part)?;
        // Table objects stay unique per workbook: the copy keeps values.
        let stripped = strip_table_parts(&src_xml);
        let max_sheet_n = img
            .files
            .iter()
            .filter_map(|(n, _)| {
                n.strip_prefix("xl/worksheets/sheet")?.strip_suffix(".xml")?.parse::<u32>().ok()
            })
            .max()
            .unwrap_or(0);
        let new_part = format!("xl/worksheets/sheet{}.xml", max_sheet_n + 1);
        img.set(&new_part, stripped.into_bytes());
        // The new sheet part needs its own content-type override.
        let ct = img.get_str("[Content_Types].xml")?;
        if !ct.contains(&format!("PartName=\"/{new_part}\"")) {
            let ov = format!("<Override PartName=\"/{new_part}\" ContentType=\"{CT_SHEET}\"/>");
            img.set(
                "[Content_Types].xml",
                insert_before(&ct, "</Types>", &ov)
                    .ok_or_else(|| {
                        XlsxEditError::MalformedPart(
                            "[Content_Types].xml".into(),
                            "no root".into(),
                        )
                    })?
                    .into_bytes(),
            );
        }
        // Copy the sheet rels (hyperlink/comment targets) verbatim.
        let src_rels = sheet_rels_name(&src_part);
        if img.get(&src_rels).is_some() {
            let bytes = img.get(&src_rels).expect("checked").to_vec();
            img.set(&sheet_rels_name(&new_part), bytes);
        }
        let max_id = entries.iter().map(|s| s.sheet_id).max().unwrap_or(0);
        let rid = next_rid(&wb_rels);
        let target = new_part.trim_start_matches("xl/").to_string();
        wb_rels = insert_before(
            &wb_rels,
            "</Relationships>",
            &format!("<Relationship Id=\"{rid}\" Type=\"{REL_WORKSHEET}\" Target=\"{target}\"/>"),
        )
        .ok_or_else(|| {
            XlsxEditError::MalformedPart(wb_rels_name.clone(), "no root".into())
        })?;
        wb_xml = insert_before(
            &wb_xml,
            "</sheets>",
            &format!(
                "<sheet name=\"{}\" sheetId=\"{}\" r:id=\"{rid}\"/>",
                esc(new),
                max_id + 1
            ),
        )
        .ok_or_else(|| {
            XlsxEditError::MalformedPart("xl/workbook.xml".into(), "no sheets".into())
        })?;
        entries.push(SheetDir {
            name: new.clone(),
            rid: rid.clone(),
            sheet_id: max_id + 1,
        });
        changes.push(format!("copy {src}->{new}"));
    }
    img.set("xl/workbook.xml", wb_xml.clone());
    img.set(&wb_rels_name, wb_rels.clone());

    // --- resolve target sheet ---
    let tab = active_tab(&wb_xml);
    let target_idx = match &plan.sheet {
        Some(want) => entries.iter().position(|s| &s.name == want).ok_or_else(|| {
            XlsxEditError::SheetNotFound(want.clone())
        })?,
        None => {
            if entries.is_empty() {
                return Err(XlsxEditError::NoSheets);
            }
            tab.min(entries.len() - 1)
        }
    };
    let sheet_title = entries[target_idx].name.clone();

    // --- --list-tables short-circuits here (no save upstream) ---
    if plan.list_tables {
        let rels_map = parse_rels(&img.get_str(&wb_rels_name).unwrap_or_default());
        let part = sheet_part_for(&entries[target_idx], &rels_map, target_idx);
        let sheet_xml = img.get_str(&part).unwrap_or_default();
        let sheet_rels = img
            .get(&sheet_rels_name(&part))
            .and_then(|b| String::from_utf8(b.clone()).ok())
            .unwrap_or_default();
        let tables = load_sheet_tables(&img, &sheet_xml, &parse_rels(&sheet_rels));
        let infos: Vec<TableInfo> = tables
            .items
            .iter()
            .map(|(_, _, name, reference, style)| TableInfo {
                name: name.clone(),
                reference: reference.clone(),
                style: style.clone(),
            })
            .collect();
        return Ok(EditOutcome {
            sheet: sheet_title,
            changes,
            xlsx: None,
            tables: Some(infos),
        });
    }

    // --- structural edits on the target sheet model ---
    let rels_map = parse_rels(&wb_rels);
    let part = sheet_part_for(&entries[target_idx], &rels_map, target_idx);
    let mut sheet_xml = img.get_str(&part)?;
    let sheet_rels_path = sheet_rels_name(&part);
    let mut sheet_rels = img
        .get(&sheet_rels_path)
        .and_then(|b| String::from_utf8(b.clone()).ok())
        .unwrap_or_else(|| {
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>"
                .to_string()
        });
    let shared = shared_strings(&img);
    let mut cells = load_cells(&sheet_xml, &shared)?;
    // Hyperlink display cache: ref -> (r:id, target).
    let mut links: HashMap<String, (String, String)> = HashMap::new();
    // Note cache: ref -> (author, text).
    let mut notes: HashMap<String, (String, String)> = HashMap::new();
    let mut tables = load_sheet_tables(&img, &sheet_xml, &parse_rels(&sheet_rels));
    let mut sheet_touched = false;

    // Load existing hyperlinks from the sheet XML.
    if let Ok(doc) = roxmltree::Document::parse(&sheet_xml) {
        for h in doc.descendants().filter(|n| {
            n.is_element()
                && n.tag_name().namespace() == Some(NS_S)
                && n.tag_name().name() == "hyperlink"
        }) {
            let r = h.attribute("ref").unwrap_or("").to_string();
            let rid = h.attribute((NS_R, "id")).unwrap_or("").to_string();
            let target = parse_rels(&sheet_rels)
                .get(&rid)
                .map(|(_, t)| t.clone())
                .unwrap_or_default();
            if !r.is_empty() {
                links.insert(r, (rid, target));
            }
        }
    }
    // Load existing notes from the comments part, if any.
    let mut comments_part: Option<String> = None;
    for (rid, (kind, target)) in parse_rels(&sheet_rels) {
        if kind == REL_COMMENTS {
            let t = target.trim_start_matches('/');
            let pname = if t.starts_with("xl/") {
                t.to_string()
            } else {
                format!("xl/worksheets/{t}")
            };
            comments_part = Some(pname.clone());
            if let Some(bytes) = img.get(&pname) {
                if let Ok(text) = String::from_utf8(bytes.to_vec()) {
                    if let Ok(doc) = roxmltree::Document::parse(&text) {
                        let authors: Vec<String> = doc
                            .descendants()
                            .filter(|n| n.is_element() && n.tag_name().name() == "author")
                            .filter_map(|n| n.text())
                            .map(str::to_string)
                            .collect();
                        for c in doc.descendants().filter(|n| {
                            n.is_element() && n.tag_name().name() == "comment"
                        }) {
                            let r = c.attribute("ref").unwrap_or("").to_string();
                            let aid: usize = c
                                .attribute("authorId")
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(0);
                            let body = c
                                .descendants()
                                .filter(|n| n.is_element() && n.tag_name().name() == "t")
                                .filter_map(|t| t.text())
                                .collect::<String>();
                            notes.insert(
                                r,
                                (
                                    authors.get(aid).cloned().unwrap_or_default(),
                                    body,
                                ),
                            );
                        }
                    }
                }
            }
            let _ = rid;
            break;
        }
    }

    let mut structural: Vec<(bool, u32, u32, bool)> = Vec::new();
    for (idx, n) in &plan.insert_rows {
        structural.push((true, *idx, *n, true));
    }
    for (idx, n) in &plan.delete_rows {
        structural.push((true, *idx, *n, false));
    }
    for (idx, n) in &plan.insert_cols {
        structural.push((false, *idx, *n, true));
    }
    for (idx, n) in &plan.delete_cols {
        structural.push((false, *idx, *n, false));
    }
    let had_structural = !structural.is_empty();
    for (axis_rows, at, n, insert) in structural {
        shift_cells(&mut cells, axis_rows, at, n, insert);
        // Shift single-cell link/note refs with the grid.
        let mut moved_links = HashMap::new();
        for (r, v) in links {
            if let Some(nr) = shift_ref(&r, axis_rows, at, n, insert) {
                moved_links.insert(nr, v);
            }
        }
        links = moved_links;
        let mut moved_notes = HashMap::new();
        for (r, v) in notes {
            if let Some(nr) = shift_ref(&r, axis_rows, at, n, insert) {
                moved_notes.insert(nr, v);
            }
        }
        notes = moved_notes;
        // Table refs are NOT adjusted (matches upstream openpyxl behavior).
        sheet_touched = true;
        changes.push(format!(
            "{}{} {at}x{n}",
            if insert { "insert" } else { "delete" },
            if axis_rows { "_rows" } else { "_cols" }
        ));
    }

    // --- --set (inferred) ---
    for (coord, raw) in &plan.sets {
        let (col, row) = split_cell_ref(coord)
            .map_err(|_| XlsxEditError::BadSpec("--set".into(), format!("{coord}={raw}")))?;
        let inferred = infer_value(raw)?;
        let mut cell = cells.get(&(col, row)).cloned().unwrap_or_else(Cell::empty);
        match inferred {
            InferredValue::Date(d) => {
                ensure_styles(&mut img)?;
                let styles = img.get_str("xl/styles.xml")?;
                let (next, xf) = add_date_xf(&styles, false)?;
                img.set("xl/styles.xml", next.into_bytes());
                cell.style = Some(xf);
                cell.value = inferred_to_cell(InferredValue::Date(d));
            }
            InferredValue::DateTime(dt) => {
                ensure_styles(&mut img)?;
                let styles = img.get_str("xl/styles.xml")?;
                let (next, xf) = add_date_xf(&styles, true)?;
                img.set("xl/styles.xml", next.into_bytes());
                cell.style = Some(xf);
                cell.value = inferred_to_cell(InferredValue::DateTime(dt));
            }
            other => cell.value = inferred_to_cell(other),
        }
        cells.insert((col, row), cell);
        sheet_touched = true;
        changes.push(format!("set {coord}"));
    }

    // --- --append (JSON types, no inference) ---
    for row_json in &plan.appends {
        let v: serde_json::Value = serde_json::from_str(row_json).map_err(|e| {
            XlsxEditError::BadRowJson("--append".into(), e.to_string())
        })?;
        let arr = v.as_array().ok_or_else(|| {
            XlsxEditError::BadRowJson("--append".into(), "needs a JSON array".into())
        })?;
        let row = max_row(&cells) + 1;
        for (i, item) in arr.iter().enumerate() {
            let data = json_to_cell(item)
                .map_err(|e| XlsxEditError::BadRowJson("--append".into(), e))?;
            if matches!(data, CellData::Empty) {
                continue;
            }
            cells.insert(
                ((i as u32) + 1, row),
                Cell {
                    value: data,
                    style: None,
                    unlocked: false,
                },
            );
        }
        sheet_touched = true;
        changes.push(format!("append row {row}"));
    }

    // --- --add-table ---
    for spec in &plan.add_tables {
        if tables.items.iter().any(|(_, _, n, _, _)| n == &spec.name) {
            return Err(XlsxEditError::BadTable(
                spec.name.clone(),
                "table already exists".to_string(),
            ));
        }
        let id = max_table_id(&img) + 1;
        let n_tables = img
            .files
            .iter()
            .filter(|(n, _)| n.starts_with("xl/tables/table") && n.ends_with(".xml"))
            .count() as u32;
        let part_name = format!("xl/tables/table{}.xml", n_tables + 1);
        img.set(
            &part_name,
            table_part_xml(id, &spec.name, &spec.reference, &spec.style).into_bytes(),
        );
        let rid = next_rid(&sheet_rels);
        let target = format!("../tables/table{}.xml", n_tables + 1);
        sheet_rels = insert_before(
            &sheet_rels,
            "</Relationships>",
            &format!("<Relationship Id=\"{rid}\" Type=\"{REL_TABLE}\" Target=\"{target}\"/>"),
        )
        .ok_or_else(|| {
            XlsxEditError::MalformedPart(sheet_rels_path.clone(), "no root".into())
        })?;
        tables.items.push((
            rid,
            part_name.clone(),
            spec.name.clone(),
            spec.reference.clone(),
            Some(spec.style.clone()),
        ));
        // Content type for the new table part.
        let ct = img.get_str("[Content_Types].xml")?;
        if !ct.contains(&format!("PartName=\"/{part_name}\"")) {
            let ov = format!("<Override PartName=\"/{part_name}\" ContentType=\"{CT_TABLE}\"/>");
            img.set(
                "[Content_Types].xml",
                insert_before(&ct, "</Types>", &ov)
                    .ok_or_else(|| {
                        XlsxEditError::MalformedPart(
                            "[Content_Types].xml".into(),
                            "no root".into(),
                        )
                    })?
                    .into_bytes(),
            );
        }
        sheet_touched = true;
        changes.push(format!("add_table {}", spec.name));
    }

    // --- --table-append (auto-extends the table range) ---
    for ta in &plan.table_appends {
        let v: serde_json::Value = serde_json::from_str(&ta.row_json).map_err(|e| {
            XlsxEditError::BadRowJson("--table-append".into(), e.to_string())
        })?;
        let arr = v.as_array().ok_or_else(|| {
            XlsxEditError::BadRowJson("--table-append".into(), "needs a JSON array".into())
        })?;
        let pos = tables
            .items
            .iter()
            .position(|(_, _, n, _, _)| n == &ta.name)
            .ok_or_else(|| XlsxEditError::TableNotFound(ta.name.clone(), sheet_title.clone()))?;
        let (_, part_name, _, reference, _) = tables.items[pos].clone();
        let (min_col, _min_row, _max_col, max_row_t) = parse_range(&reference).map_err(|e| {
            XlsxEditError::BadTable(ta.name.clone(), e.to_string())
        })?;
        let new_row = max_row_t + 1;
        for (i, item) in arr.iter().enumerate() {
            let data = json_to_cell(item)
                .map_err(|e| XlsxEditError::BadRowJson("--table-append".into(), e))?;
            if matches!(data, CellData::Empty) {
                continue;
            }
            cells.insert(
                (min_col + i as u32, new_row),
                Cell {
                    value: data,
                    style: None,
                    unlocked: false,
                },
            );
        }
        let (a, b, c, _) = parse_range(&reference).map_err(|e| {
            XlsxEditError::BadTable(ta.name.clone(), e.to_string())
        })?;
        let new_ref = range_string(a, b, c, new_row);
        let old_xml = img.get_str(&part_name)?;
        let updated = old_xml.replace(
            &format!("ref=\"{}\"", esc(&reference)),
            &format!("ref=\"{}\"", esc(&new_ref)),
        );
        img.set(&part_name, updated.into_bytes());
        tables.items[pos].3 = new_ref.clone();
        sheet_touched = true;
        changes.push(format!("table_append {} -> {new_ref}", ta.name));
    }

    // --- defined names ---
    let mut defined: Vec<(String, String)> = Vec::new();
    if let Ok(doc) = roxmltree::Document::parse(&wb_xml) {
        for n in doc.descendants().filter(|n| {
            n.is_element()
                && n.tag_name().namespace() == Some(NS_S)
                && n.tag_name().name() == "definedName"
        }) {
            defined.push((
                n.attribute("name").unwrap_or("").to_string(),
                n.text().unwrap_or("").to_string(),
            ));
        }
    }
    for (name, attr) in &plan.define_names {
        match defined.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = attr.clone(),
            None => defined.push((name.clone(), attr.clone())),
        }
        changes.push(format!("define_name {name}"));
    }
    for name in &plan.delete_names {
        let pos = defined.iter().position(|(n, _)| n == name).ok_or_else(|| {
            XlsxEditError::NameNotFound(name.clone())
        })?;
        defined.remove(pos);
        changes.push(format!("delete_name {name}"));
    }
    if !plan.define_names.is_empty() || !plan.delete_names.is_empty() {
        let mut block = String::from("<definedNames>");
        for (n, a) in &defined {
            block.push_str(&format!("<definedName name=\"{}\">{}</definedName>", esc(n), esc(a)));
        }
        block.push_str("</definedNames>");
        wb_xml = match wb_xml.find("<definedNames") {
            Some(_) => replace_block(&wb_xml, "<definedNames", "</definedNames>", &block)
                .ok_or_else(|| {
                    XlsxEditError::MalformedPart("xl/workbook.xml".into(), "bad names".into())
                })?,
            None => insert_before(&wb_xml, "</workbook>", &block).ok_or_else(|| {
                XlsxEditError::MalformedPart("xl/workbook.xml".into(), "no root".into())
            })?,
        };
        img.set("xl/workbook.xml", wb_xml.clone());
    }

    // --- hyperlinks ---
    for h in &plan.hyperlinks {
        let (col, row) = split_cell_ref(&h.cell)
            .map_err(|_| XlsxEditError::BadSpec("--hyperlink".into(), h.cell.clone()))?;
        let mut cell = cells.get(&(col, row)).cloned().unwrap_or_else(Cell::empty);
        let is_empty = matches!(cell.value, CellData::Empty);
        if !h.text.is_empty() {
            cell.value = CellData::Text(h.text.clone());
        } else if is_empty {
            cell.value = CellData::Text(h.url.clone());
        }
        cells.insert((col, row), cell);
        let rid = match links.get(&h.cell).cloned() {
            Some((existing, _)) => {
                // Point the existing rel at the new target.
                update_rel_target(&mut sheet_rels, &existing, &h.url);
                existing
            }
            None => {
                let rid = next_rid(&sheet_rels);
                sheet_rels = insert_before(
                    &sheet_rels,
                    "</Relationships>",
                    &format!(
                        "<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
                        esc(&h.url)
                    ),
                )
                .ok_or_else(|| {
                    XlsxEditError::MalformedPart(sheet_rels_path.clone(), "no root".into())
                })?;
                rid
            }
        };
        links.insert(h.cell.clone(), (rid, h.url.clone()));
        sheet_touched = true;
        changes.push(format!("hyperlink {}", h.cell));
    }

    // --- notes ---
    for n in &plan.notes {
        notes.insert(n.cell.clone(), (n.author.clone(), n.text.clone()));
        sheet_touched = true;
        changes.push(format!("note {}", n.cell));
    }
    for coord in &plan.clear_notes {
        split_cell_ref(coord)
            .map_err(|_| XlsxEditError::BadSpec("--clear-note".into(), coord.clone()))?;
        notes.remove(coord);
        sheet_touched = true;
        changes.push(format!("clear_note {coord}"));
    }

    // --- protect (+unlock) ---
    if let Some(password) = &plan.protect {
        for rng in &plan.unlocks {
            let (c1, r1, c2, r2) = parse_range(rng).map_err(|_| {
                XlsxEditError::BadSpec("--unlock".into(), rng.clone())
            })?;
            ensure_styles(&mut img)?;
            for r in r1..=r2 {
                for c in c1..=c2 {
                    let mut cell = cells.get(&(c, r)).cloned().unwrap_or_else(Cell::empty);
                    let styles = img.get_str("xl/styles.xml")?;
                    let (next, xf) = add_unlocked_xf(&styles, cell.style)?;
                    img.set("xl/styles.xml", next.into_bytes());
                    cell.style = Some(xf);
                    cell.unlocked = true;
                    cells.insert((c, r), cell);
                }
            }
            sheet_touched = true;
        }
        let prot = if password.is_empty() {
            "<sheetProtection sheet=\"1\"/>".to_string()
        } else {
            format!(
                "<sheetProtection password=\"{}\" sheet=\"1\"/>",
                hash_sheet_password(password)
            )
        };
        sheet_xml = match sheet_xml.find("<sheetProtection") {
            Some(_) => {
                let start = sheet_xml.find("<sheetProtection").expect("found");
                let tag_end = sheet_xml[start..]
                    .find('>')
                    .map(|i| start + i + 1)
                    .expect("valid tag");
                let tag = &sheet_xml[start..tag_end];
                let end = if tag.ends_with("/>") {
                    tag_end
                } else {
                    sheet_xml[tag_end..]
                        .find("</sheetProtection>")
                        .map(|i| tag_end + i + "</sheetProtection>".len())
                        .unwrap_or(tag_end)
                };
                format!("{}{}{}", &sheet_xml[..start], prot, &sheet_xml[end..])
            }
            None => insert_before(&sheet_xml, "</worksheet>", &prot).ok_or_else(|| {
                XlsxEditError::MalformedPart("worksheet".into(), "no root".into())
            })?,
        };
        sheet_touched = true;
        changes.push(format!(
            "protect {sheet_title}{}",
            if plan.unlocks.is_empty() {
                String::new()
            } else {
                format!(" (unlocked {} ranges)", plan.unlocks.len())
            }
        ));
    }

    // --- recalc ---
    if plan.recalc {
        wb_xml = match wb_xml.find("<calcPr") {
            Some(start) => {
                let tag_end = wb_xml[start..]
                    .find('>')
                    .map(|i| start + i + 1)
                    .expect("valid tag");
                let tag = wb_xml[start..tag_end].to_string();
                let fixed = if tag.contains("fullCalcOnLoad") {
                    tag.replacen("fullCalcOnLoad=\"0\"", "fullCalcOnLoad=\"1\"", 1)
                } else if tag.ends_with("/>") {
                    tag.replacen("/>", " fullCalcOnLoad=\"1\"/>", 1)
                } else {
                    tag.replacen(">", " fullCalcOnLoad=\"1\">", 1)
                };
                format!("{}{}{}", &wb_xml[..start], fixed, &wb_xml[tag_end..])
            }
            None => insert_before(&wb_xml, "</workbook>", "<calcPr fullCalcOnLoad=\"1\"/>")
                .ok_or_else(|| {
                    XlsxEditError::MalformedPart("xl/workbook.xml".into(), "no root".into())
                })?,
        };
        img.set("xl/workbook.xml", wb_xml.clone());
        changes.push("fullCalcOnLoad".to_string());
    }

    // --- write back: sheet data, hyperlinks, tables, comments, rels ---
    if sheet_touched {
        sheet_xml = replace_sheet_data(&sheet_xml, &render_sheet_data(&cells))?;
        // Hyperlinks block: rebuild from the link cache.
        sheet_xml = rebuild_hyperlinks_block(&sheet_xml, &links)?;
        // Table parts block: rebuild from the table cache.
        sheet_xml = rebuild_table_parts_block(&sheet_xml, &tables)?;
        img.set(&part, sheet_xml.into_bytes());
        // Comments part: rebuild from the note cache when notes changed or
        // structural shifts may have moved existing note refs.
        let comments_dirty = !plan.notes.is_empty()
            || !plan.clear_notes.is_empty()
            || (had_structural && (comments_part.is_some() || !notes.is_empty()));
        if comments_dirty {
            write_comments(&mut img, &mut sheet_rels, &sheet_rels_path, &mut comments_part, &notes)?;
        }
        // write_comments may have created the rels file or added the
        // comments rel; persist the final text.
        img.set(&sheet_rels_path, sheet_rels.clone().into_bytes());
        // Unlock flags persist via the xf index already stored per cell.
    }

    let bytes = img.to_bytes()?;
    Ok(EditOutcome {
        sheet: sheet_title,
        changes,
        xlsx: Some(bytes),
        tables: None,
    })
}

fn strip_table_parts(sheet_xml: &str) -> String {
    let mut out = sheet_xml.to_string();
    while let Some(start) = out.find("<tableParts") {
        let tag_end = match out[start..].find('>') {
            Some(i) => start + i + 1,
            None => break,
        };
        let tag = out[start..tag_end].to_string();
        let end = if tag.ends_with("/>") {
            tag_end
        } else {
            match out[tag_end..].find("</tableParts>") {
                Some(i) => tag_end + i + "</tableParts>".len(),
                None => break,
            }
        };
        out.replace_range(start..end, "");
    }
    // Fix the orphaned count by dropping the whole block (done above).
    out
}

fn rebuild_hyperlinks_block(
    sheet_xml: &str,
    links: &HashMap<String, (String, String)>,
) -> Result<String, XlsxEditError> {
    let mut xml = sheet_xml.to_string();
    // Remove the old block entirely, then re-emit when non-empty.
    loop {
        let Some(start) = xml.find("<hyperlinks") else {
            break;
        };
        let tag_end = xml[start..].find('>').map(|i| start + i + 1).ok_or_else(|| {
            XlsxEditError::MalformedPart("worksheet".into(), "bad hyperlinks".into())
        })?;
        let tag = xml[start..tag_end].to_string();
        let end = if tag.ends_with("/>") {
            tag_end
        } else {
            xml[tag_end..]
                .find("</hyperlinks>")
                .map(|i| tag_end + i + "</hyperlinks>".len())
                .ok_or_else(|| {
                    XlsxEditError::MalformedPart("worksheet".into(), "bad hyperlinks".into())
                })?
        };
        xml.replace_range(start..end, "");
    }
    if links.is_empty() {
        return Ok(xml);
    }
    let mut refs: Vec<&String> = links.keys().collect();
    refs.sort();
    let mut block = String::from("<hyperlinks>");
    for r in refs {
        let (rid, _) = &links[r];
        block.push_str(&format!("<hyperlink ref=\"{r}\" r:id=\"{rid}\"/>"));
    }
    block.push_str("</hyperlinks>");
    // Schema order puts hyperlinks late: before pageMargins when present.
    if xml.contains("<pageMargins") {
        insert_before(&xml, "<pageMargins", &block).ok_or_else(|| {
            XlsxEditError::MalformedPart("worksheet".into(), "no anchor".into())
        })
    } else {
        insert_before(&xml, "</worksheet>", &block).ok_or_else(|| {
            XlsxEditError::MalformedPart("worksheet".into(), "no root".into())
        })
    }
}

fn rebuild_table_parts_block(sheet_xml: &str, tables: &SheetTables) -> Result<String, XlsxEditError> {
    let mut xml = sheet_xml.to_string();
    loop {
        let Some(start) = xml.find("<tableParts") else {
            break;
        };
        let tag_end = xml[start..].find('>').map(|i| start + i + 1).ok_or_else(|| {
            XlsxEditError::MalformedPart("worksheet".into(), "bad tableParts".into())
        })?;
        let tag = xml[start..tag_end].to_string();
        let end = if tag.ends_with("/>") {
            tag_end
        } else {
            xml[tag_end..]
                .find("</tableParts>")
                .map(|i| tag_end + i + "</tableParts>".len())
                .ok_or_else(|| {
                    XlsxEditError::MalformedPart("worksheet".into(), "bad tableParts".into())
                })?
        };
        xml.replace_range(start..end, "");
    }
    if tables.items.is_empty() {
        return Ok(xml);
    }
    let mut block = format!("<tableParts count=\"{}\">", tables.items.len());
    for (rid, _, _, _, _) in &tables.items {
        block.push_str(&format!("<tablePart r:id=\"{rid}\"/>"));
    }
    block.push_str("</tableParts>");
    if xml.contains("<hyperlinks") {
        insert_before(&xml, "<hyperlinks", &block).ok_or_else(|| {
            XlsxEditError::MalformedPart("worksheet".into(), "no anchor".into())
        })
    } else if xml.contains("<pageMargins") {
        insert_before(&xml, "<pageMargins", &block).ok_or_else(|| {
            XlsxEditError::MalformedPart("worksheet".into(), "no anchor".into())
        })
    } else {
        insert_before(&xml, "</worksheet>", &block).ok_or_else(|| {
            XlsxEditError::MalformedPart("worksheet".into(), "no root".into())
        })
    }
}

fn update_rel_target(rels: &mut String, rid: &str, target: &str) {
    let needle = format!("Id=\"{rid}\"");
    let Some(start) = rels.find(&needle) else {
        return;
    };
    let tag_start = rels[..start].rfind('<').unwrap_or(start);
    let tag_end = rels[start..].find('>').map(|i| start + i + 1).unwrap_or(rels.len());
    let mut tag = rels[tag_start..tag_end].to_string();
    if let Some(ts) = tag.find("Target=\"") {
        let vs = ts + "Target=\"".len();
        if let Some(ve) = tag[vs..].find('"') {
            tag.replace_range(vs..vs + ve, &esc(target));
            rels.replace_range(tag_start..tag_end, &tag);
        }
    }
}

fn comments_target(part: &str) -> String {
    // Sheet rels live in xl/worksheets/_rels/, so point at ../../comments/.
    match part.strip_prefix("xl/comments/") {
        Some(rest) => format!("../../comments/{rest}"),
        None => part.to_string(),
    }
}

fn write_comments(
    img: &mut WorkbookImage,
    sheet_rels: &mut String,
    sheet_rels_path: &str,
    comments_part: &mut Option<String>,
    notes: &HashMap<String, (String, String)>,
) -> Result<(), XlsxEditError> {
    if notes.is_empty() {
        // Keep an existing (now empty) part rather than rewiring rels.
        if let Some(part) = comments_part.clone() {
            let empty = "<comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><authors/><commentList/></comments>";
            img.set(&part, empty.as_bytes().to_vec());
        }
        return Ok(());
    }
    let part = match comments_part.clone() {
        Some(p) => p,
        None => {
            let n = img
                .files
                .iter()
                .filter_map(|(nm, _)| {
                    nm.strip_prefix("xl/comments/comment")?
                        .strip_suffix(".xml")?
                        .parse::<u32>()
                        .ok()
                })
                .max()
                .unwrap_or(0)
                + 1;
            let p = format!("xl/comments/comment{n}.xml");
            let rid = next_rid(sheet_rels);
            *sheet_rels = insert_before(
                sheet_rels,
                "</Relationships>",
                &format!("<Relationship Id=\"{rid}\" Type=\"{REL_COMMENTS}\" Target=\"{}\"/>", comments_target(&p)),
            )
            .ok_or_else(|| {
                XlsxEditError::MalformedPart(sheet_rels_path.to_string(), "no root".into())
            })?;
            img.set(sheet_rels_path, sheet_rels.clone().into_bytes());
            let ct = img.get_str("[Content_Types].xml")?;
            if !ct.contains(&format!("PartName=\"/{p}\"")) {
                let ov =
                    format!("<Override PartName=\"/{p}\" ContentType=\"{CT_COMMENTS}\"/>");
                img.set(
                    "[Content_Types].xml",
                    insert_before(&ct, "</Types>", &ov)
                        .ok_or_else(|| {
                            XlsxEditError::MalformedPart(
                                "[Content_Types].xml".into(),
                                "no root".into(),
                            )
                        })?
                        .into_bytes(),
                );
            }
            *comments_part = Some(p.clone());
            p
        }
    };
    let mut authors: Vec<String> = Vec::new();
    let mut sorted: Vec<(&String, &(String, String))> = notes.iter().collect();
    sorted.sort_by_key(|(r, _)| *r);
    let mut list = String::new();
    for (r, (author, text)) in &sorted {
        let aid = match authors.iter().position(|a| a == *author) {
            Some(i) => i,
            None => {
                authors.push((*author).clone());
                authors.len() - 1
            }
        };
        list.push_str(&format!(
            "<comment ref=\"{r}\" authorId=\"{aid}\"><text><t>{}</t></text></comment>",
            esc(text)
        ));
    }
    let mut auth_xml = String::from("<authors>");
    for a in &authors {
        auth_xml.push_str(&format!("<author>{}</author>", esc(a)));
    }
    auth_xml.push_str("</authors>");
    let xml = format!(
        "<comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">{auth_xml}<commentList>{list}</commentList></comments>"
    );
    img.set(&part, xml.into_bytes());
    Ok(())
}

/// Read `input`, apply `plan`, write `output` (parent directories must
/// exist; a missing input or unwritable output is an [`XlsxEditError::Io`]).
pub fn apply_file(
    input: &Path,
    output: &Path,
    plan: &EditPlan,
) -> Result<EditOutcome, XlsxEditError> {
    std::fs::read(input)
        .map_err(|e| XlsxEditError::Io(input.display().to_string(), e.to_string()))?;
    let outcome = apply_bytes(&data, plan)?;
    if let Some(bytes) = &outcome.xlsx {
        std::fs::write(output, bytes)
            .map_err(|e| XlsxEditError::Io(output.display().to_string(), e.to_string()))?;
    }
    Ok(outcome)
}
