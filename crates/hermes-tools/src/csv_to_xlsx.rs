//! CSV file converted to a styled `.xlsx` workbook with type inference.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/csv_to_xlsx.py`
//! @ `a6d60ed` (104 LOC). Upstream uses `csv.reader` plus `openpyxl`
//! (`Workbook`, bold header fill, frozen top row, autofilter, column
//! widths); this port parses CSV and writes the OOXML parts directly with
//! the crate's existing `zip` stack (same approach as the sibling
//! `xlsx_to_csv` port), so no new dependency was needed and `Cargo.toml`
//! is untouched.
//!
//! Upstream `infer` mapping (preserved exactly):
//! - `""` becomes an empty cell (`None`);
//! - `"true"`/`"false"` (case-insensitive, exact match) become booleans;
//! - `int(text)` then `float(text)` (Python semantics: surrounding
//!   whitespace tolerated);
//! - `date.fromisoformat` (`YYYY-MM-DD`) then `datetime.fromisoformat`;
//! - everything else stays a string. The header row (`i == 0`) is never
//!   inferred, and `--no-infer` keeps every cell a string.
//!
//! Styling (upstream `--plain` disables it): bold header row with a light
//! fill (`DDEBF7`), frozen top row (`A2`), autofilter over the data range,
//! column widths sized to the longest raw cell plus padding (capped at 60).
//!
//! DOCUMENTED DIVERGENCES:
//! - Integers outside the `i64` range stay strings (Python ints are
//!   unbounded); floats that parse to non-finite (`nan`/`inf`) stay
//!   strings (Excel cannot store them as numbers).
//! - Underscore digit separators (`1_000`) stay strings; Python's
//!   `int`/`float` accept them.
//! - `date.fromisoformat` basic format (`YYYYMMDD`) and timezone-aware
//!   datetimes stay strings; only naive `YYYY-MM-DD` dates and naive
//!   `YYYY-MM-DD[T ]HH:MM[:SS[.ffffff]]` datetimes infer.
//! - Python float `str` rendering (`7.0`, exponents) is reproduced for
//!   common magnitudes; extreme exponents may render without `e` notation.
//! - Strings are stored as inline strings (`t="inlineStr"`) instead of a
//!   shared-strings table; `openpyxl` reads both identically.
//! - Blank CSV lines yield empty rows (`[]`), matching `csv.reader`.
//! - `--encoding` supports `utf-8`, `utf-8-sig`, `cp1252`/`windows-1252`,
//!   and `latin-1`/`iso-8859-1` (plus `ascii` as UTF-8); other codecs are
//!   an [`CsvToXlsxError::UnsupportedEncoding`] error.
//! - Sheet names over 31 chars, empty names, or names containing
//!   `: \ / ? * [` `]` are an [`CsvToXlsxError::InvalidSheetName`] error
//!   (upstream lets `openpyxl` raise `ValueError` there).
//! - Errors: upstream prints `{"ok": false, ...}` to stderr and exits 1;
//!   the library returns [`CsvToXlsxError`] and offers [`error_json`]
//!   for the same shape.

use std::io::Write;
use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, Timelike};

/// Longest-cell cap for column widths (upstream `MAX_COL_WIDTH`).
pub const MAX_COL_WIDTH: usize = 60;
/// Padding added to the longest cell (upstream `COL_PADDING`).
pub const COL_PADDING: usize = 2;
/// Width used for columns with no cells (upstream `DEFAULT_COL_WIDTH`).
pub const DEFAULT_COL_WIDTH: usize = 8;

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const NS_OFFICE_DOC: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Forbidden sheet-name characters (mirrors the `openpyxl` title rule).
const FORBIDDEN_TITLE_CHARS: [char; 7] = [':', '\\', '/', '?', '*', '[', ']'];

/// One inferred cell value (upstream `infer` result; `None` is [`CellValue::Empty`]).
#[derive(Debug, Clone, PartialEq)]
pub enum CellValue {
    /// Empty string input (upstream `None`).
    Empty,
    /// `true`/`false` (case-insensitive).
    Bool(bool),
    /// Parsed with Python `int` semantics (whitespace tolerated).
    Int(i64),
    /// Parsed with Python `float` semantics (finite only).
    Float(f64),
    /// `YYYY-MM-DD`.
    Date(NaiveDate),
    /// Naive `YYYY-MM-DD[T ]HH:MM[:SS[.ffffff]]`.
    DateTime(NaiveDateTime),
    /// Everything else, including the whole header row.
    Text(String),
}

/// Upstream `infer`: empty to `None`, bool, int, float, ISO date,
/// ISO datetime, else the original string.
pub fn infer(text: &str) -> CellValue {
    if text.is_empty() {
        return CellValue::Empty;
    }
    let low = text.to_lowercase();
    if low == "true" {
        return CellValue::Bool(true);
    }
    if low == "false" {
        return CellValue::Bool(false);
    }
    let trimmed = text.trim();
    if !trimmed.is_empty() {
        if let Ok(v) = trimmed.parse::<i64>() {
            return CellValue::Int(v);
        }
        if let Ok(v) = trimmed.parse::<f64>() {
            if v.is_finite() {
                return CellValue::Float(v);
            }
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return CellValue::Date(d);
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(text, fmt) {
            return CellValue::DateTime(dt);
        }
    }
    CellValue::Text(text.to_string())
}

/// Python `str(float)` rendering for stored numbers (`7.0`, `1500.5`).
pub fn python_float_text(v: f64) -> String {
    if v.fract() == 0.0 && v.is_finite() && v.abs() < 1e15 {
        format!("{v:.1}")
    } else {
        format!("{v:?}")
    }
}

/// Input decoding. Upstream `--encoding` defaults to `utf-8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CsvEncoding {
    /// Plain UTF-8, strict.
    #[default]
    Utf8,
    /// UTF-8 with a leading BOM stripped (`utf-8-sig`).
    Utf8Sig,
    /// Windows-1252 (superset of `cp1252`; upstream `--encoding cp1252`).
    Cp1252,
    /// ISO-8859-1 byte-to-codepoint mapping.
    Latin1,
}

/// Parse `--encoding` (case-insensitive, `-`/`_` interchangeable).
pub fn parse_encoding(name: &str) -> Result<CsvEncoding, CsvToXlsxError> {
    let norm: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == '_' { '-' } else { c })
        .collect();
    match norm.as_str() {
        "utf-8" | "utf8" | "ascii" => Ok(CsvEncoding::Utf8),
        "utf-8-sig" | "utf8-sig" => Ok(CsvEncoding::Utf8Sig),
        "cp1252" | "windows-1252" => Ok(CsvEncoding::Cp1252),
        "latin-1" | "latin1" | "iso-8859-1" | "iso8859-1" => Ok(CsvEncoding::Latin1),
        _ => Err(CsvToXlsxError::UnsupportedEncoding(name.to_string())),
    }
}

/// One Windows-1252 byte to its character; `None` for the five undefined
/// bytes (`0x81 0x8D 0x8F 0x90 0x9D`).
fn cp1252_byte(b: u8) -> Option<char> {
    match b {
        0x00..=0x7F | 0xA0..=0xFF => Some(b as char),
        0x80 => Some('\u{20AC}'),
        0x82 => Some('\u{201A}'),
        0x83 => Some('\u{0192}'),
        0x84 => Some('\u{201E}'),
        0x85 => Some('\u{2026}'),
        0x86 => Some('\u{2020}'),
        0x87 => Some('\u{2021}'),
        0x88 => Some('\u{02C6}'),
        0x89 => Some('\u{2030}'),
        0x8A => Some('\u{0160}'),
        0x8B => Some('\u{2039}'),
        0x8C => Some('\u{0152}'),
        0x8E => Some('\u{017D}'),
        0x91 => Some('\u{2018}'),
        0x92 => Some('\u{2019}'),
        0x93 => Some('\u{201C}'),
        0x94 => Some('\u{201D}'),
        0x95 => Some('\u{2022}'),
        0x96 => Some('\u{2013}'),
        0x97 => Some('\u{2014}'),
        0x98 => Some('\u{02DC}'),
        0x99 => Some('\u{2122}'),
        0x9A => Some('\u{0161}'),
        0x9B => Some('\u{203A}'),
        0x9C => Some('\u{0153}'),
        0x9E => Some('\u{017E}'),
        0x9F => Some('\u{0178}'),
        _ => None,
    }
}

/// Decode raw CSV bytes with the selected `--encoding`.
pub fn decode_csv_bytes(data: &[u8], encoding: CsvEncoding) -> Result<String, CsvToXlsxError> {
    let label = match encoding {
        CsvEncoding::Utf8 => "utf-8",
        CsvEncoding::Utf8Sig => "utf-8-sig",
        CsvEncoding::Cp1252 => "cp1252",
        CsvEncoding::Latin1 => "latin-1",
    };
    match encoding {
        CsvEncoding::Utf8 => {
            String::from_utf8(data.to_vec())
                .map_err(|e| CsvToXlsxError::InvalidEncoding(label.to_string(), e.to_string()))
        }
        CsvEncoding::Utf8Sig => {
            let raw = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
            String::from_utf8(raw.to_vec())
                .map_err(|e| CsvToXlsxError::InvalidEncoding(label.to_string(), e.to_string()))
        }
        CsvEncoding::Latin1 => Ok(data.iter().map(|&b| b as char).collect()),
        CsvEncoding::Cp1252 => {
            let mut out = String::with_capacity(data.len());
            for &b in data {
                match cp1252_byte(b) {
                    Some(c) => out.push(c),
                    None => {
                        return Err(CsvToXlsxError::InvalidEncoding(
                            label.to_string(),
                            format!("undefined cp1252 byte 0x{b:02X}"),
                        ));
                    }
                }
            }
            Ok(out)
        }
    }
}

/// Conversion options mirroring the upstream CLI flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvToXlsxOptions {
    /// `--sheet-name` (default `Sheet1`).
    pub sheet_name: String,
    /// `--encoding` (default UTF-8).
    pub encoding: CsvEncoding,
    /// `--delimiter` (default `,`; exactly one character).
    pub delimiter: char,
    /// `--no-infer`: keep every cell a string.
    pub no_infer: bool,
    /// `--plain`: skip header styling, freeze, and autofilter.
    pub plain: bool,
}

impl Default for CsvToXlsxOptions {
    fn default() -> Self {
        Self {
            sheet_name: "Sheet1".to_string(),
            encoding: CsvEncoding::Utf8,
            delimiter: ',',
            no_infer: false,
            plain: false,
        }
    }
}

impl CsvToXlsxOptions {
    /// Validate `--delimiter`: the `csv` reader requires 1 character.
    pub fn parse_delimiter(raw: &str) -> Result<char, CsvToXlsxError> {
        let mut chars = raw.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Ok(c),
            _ => Err(CsvToXlsxError::BadDelimiter(raw.to_string())),
        }
    }
}

/// Typed failure for every conversion stage. Messages carry paths and
/// sheet names only, never file content.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CsvToXlsxError {
    /// `--delimiter` was not exactly one character.
    #[error("delimiter must be a single character")]
    BadDelimiter(String),
    /// `--encoding` names no supported codec.
    #[error("unsupported encoding: {0}")]
    UnsupportedEncoding(String),
    /// Bytes do not decode with the selected `--encoding`.
    #[error("cannot decode CSV with {0}: {1}")]
    InvalidEncoding(String, String),
    /// CSV text has an unterminated quoted field.
    #[error("malformed CSV: {0}")]
    MalformedCsv(String),
    /// Sheet name breaks the `openpyxl` title rule.
    #[error("invalid sheet name: {0}")]
    InvalidSheetName(String),
    /// The XLSX zip itself could not be written.
    #[error("cannot write XLSX: {0}")]
    XlsxBuild(String),
    /// Filesystem failure reading the input or writing the output.
    #[error("io error at {0}: {1}")]
    Io(String, String),
}

/// Successful conversion: sheet title, row count, workbook bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionReport {
    /// Sheet title written (`--sheet-name`).
    pub sheet: String,
    /// CSV rows converted (the upstream `rows` count, header included).
    pub rows: usize,
    /// The `.xlsx` workbook bytes.
    pub xlsx: Vec<u8>,
}

/// Successful file conversion: sheet title and row count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertedFile {
    /// Sheet title written (`--sheet-name`).
    pub sheet: String,
    /// CSV rows converted (the upstream `rows` count, header included).
    pub rows: usize,
}

/// `{"ok": true, "output": ..., "rows": ...}` (upstream stdout; key
/// order preserved).
pub fn success_json(output: &str, rows: usize) -> String {
    serde_json::json!({"ok": true, "output": output, "rows": rows}).to_string()
}

/// `{"ok": false, "error": ...}` (upstream stderr on failure).
pub fn error_json(err: &CsvToXlsxError) -> String {
    serde_json::json!({"ok": false, "error": err.to_string()}).to_string()
}

/// Parse CSV text with `csv.reader` defaults for the given delimiter:
/// `"` quoting with `""` escapes; `\r\n`, `\n`, and `\r` end rows
/// (inside quotes they are data); blank lines yield empty rows.
pub fn parse_csv(text: &str, delimiter: char) -> Result<Vec<Vec<String>>, CsvToXlsxError> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
        } else if c == delimiter {
            row.push(std::mem::take(&mut field));
        } else if c == '\r' || c == '\n' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if field.is_empty() && row.is_empty() {
                rows.push(Vec::new());
            } else {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
        } else {
            field.push(c);
        }
    }
    if in_quotes {
        return Err(CsvToXlsxError::MalformedCsv(
            "unterminated quoted field".to_string(),
        ));
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

/// Validate `--sheet-name` with the `openpyxl` title rule (non-empty,
/// at most 31 characters, none of `: \ / ? * [` `]`).
pub fn validate_sheet_name(name: &str) -> Result<(), CsvToXlsxError> {
    if name.is_empty() {
        return Err(CsvToXlsxError::InvalidSheetName(
            "sheet name must not be empty".to_string(),
        ));
    }
    if name.chars().count() > 31 {
        return Err(CsvToXlsxError::InvalidSheetName(format!(
            "sheet name {name:?} exceeds 31 characters"
        )));
    }
    if name.chars().any(|c| FORBIDDEN_TITLE_CHARS.contains(&c)) {
        return Err(CsvToXlsxError::InvalidSheetName(format!(
            "sheet name {name:?} contains : \\ / ? * [ or ]"
        )));
    }
    Ok(())
}

/// Column widths from the raw CSV strings (upstream `ws.column_dimensions`
/// rule): longest char count plus padding, capped at [`MAX_COL_WIDTH`];
/// empty columns use [`DEFAULT_COL_WIDTH`].
pub fn column_widths(rows: &[Vec<String>]) -> Vec<f64> {
    let max_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = Vec::with_capacity(max_cols);
    for col in 0..max_cols {
        let mut longest: Option<usize> = None;
        for r in rows {
            if let Some(cell) = r.get(col) {
                let len = cell.chars().count();
                longest = Some(longest.map_or(len, |m: usize| m.max(len)));
            }
        }
        let longest = longest.unwrap_or(DEFAULT_COL_WIDTH);
        out.push((longest + COL_PADDING).min(MAX_COL_WIDTH) as f64);
    }
    out
}

fn excel_base() -> NaiveDate {
    // `expect` is safe: the literal is a valid calendar date.
    NaiveDate::from_ymd_opt(1899, 12, 30).expect("excel date base")
}

/// Excel serial for a pure date (days since 1899-12-30).
pub fn date_to_serial(date: NaiveDate) -> f64 {
    (date - excel_base()).num_days() as f64
}

/// Excel serial for a datetime (fractional day for the time part).
pub fn datetime_to_serial(dt: NaiveDateTime) -> f64 {
    date_to_serial(dt.date())
        + (f64::from(dt.time().num_seconds_from_midnight())
            + f64::from(dt.time().nanosecond()) / 1_000_000_000.0)
            / 86_400.0
}

fn format_serial(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// 1-based column index to letters (`1 -> A`, `27 -> AA`).
pub fn col_letter(mut idx: usize) -> String {
    let mut out = Vec::new();
    while idx > 0 {
        let rem = (idx - 1) % 26;
        out.push((b'A' + rem as u8) as char);
        idx = (idx - 1) / 26;
    }
    out.iter().rev().collect()
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// Render one cell; `None` for empty cells (sparse, like `openpyxl`).
/// `header_style` marks header-row strings with the bold/fill style.
fn cell_xml(col: usize, row_no: usize, value: &CellValue, header_style: bool) -> Option<String> {
    let cell_ref = format!("{}{}", col_letter(col + 1), row_no);
    match value {
        CellValue::Empty => None,
        CellValue::Bool(b) => Some(format!(
            "<c r=\"{cell_ref}\" t=\"b\"><v>{}</v></c>",
            if *b { "1" } else { "0" }
        )),
        CellValue::Int(v) => Some(format!("<c r=\"{cell_ref}\"><v>{v}</v></c>")),
        CellValue::Float(v) => Some(format!(
            "<c r=\"{cell_ref}\"><v>{}</v></c>",
            python_float_text(*v)
        )),
        CellValue::Date(d) => Some(format!(
            "<c r=\"{cell_ref}\" s=\"2\"><v>{}</v></c>",
            format_serial(date_to_serial(*d))
        )),
        CellValue::DateTime(dt) => Some(format!(
            "<c r=\"{cell_ref}\" s=\"3\"><v>{}</v></c>",
            format_serial(datetime_to_serial(*dt))
        )),
        CellValue::Text(s) => {
            let style = if header_style { " s=\"1\"" } else { "" };
            Some(format!(
                "<c r=\"{cell_ref}\" t=\"inlineStr\"{style}><is><t xml:space=\"preserve\">{}</t></is></c>",
                xml_escape(s)
            ))
        }
    }
}

fn styles_xml() -> &'static str {
    concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
        "<styleSheet xmlns=\"",
        NS_S,
        "\">",
        "<numFmts count=\"2\">",
        "<numFmt numFmtId=\"165\" formatCode=\"yyyy-mm-dd\"/>",
        "<numFmt numFmtId=\"166\" formatCode=\"yyyy-mm-ddTh:mm:ss\"/>",
        "</numFmts>",
        "<fonts count=\"2\">",
        "<font><sz val=\"11\"/><name val=\"Calibri\"/></font>",
        "<font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font>",
        "</fonts>",
        "<fills count=\"3\">",
        "<fill><patternFill patternType=\"none\"/></fill>",
        "<fill><patternFill patternType=\"gray125\"/></fill>",
        "<fill><patternFill patternType=\"solid\">",
        "<fgColor rgb=\"FFDDEBF7\"/><bgColor indexed=\"64\"/>",
        "</patternFill></fill>",
        "</fills>",
        "<borders count=\"1\">",
        "<border><left/><right/><top/><bottom/><diagonal/></border>",
        "</borders>",
        "<cellStyleXfs count=\"1\">",
        "<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>",
        "</cellStyleXfs>",
        "<cellXfs count=\"4\">",
        "<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>",
        "<xf numFmtId=\"0\" fontId=\"1\" fillId=\"2\" borderId=\"0\" xfId=\"0\" applyFont=\"1\" applyFill=\"1\"/>",
        "<xf numFmtId=\"165\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/>",
        "<xf numFmtId=\"166\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/>",
        "</cellXfs>",
        "<cellStyles count=\"1\">",
        "<cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/>",
        "</cellStyles>",
        "</styleSheet>",
    )
}

/// Build the `.xlsx` workbook bytes from raw CSV rows (pure seam; no
/// filesystem). Types come from [`infer`] (header row stays strings
/// unless `no_infer`); widths come from the raw strings.
pub fn build_workbook(
    rows: &[Vec<String>],
    opts: &CsvToXlsxOptions,
) -> Result<Vec<u8>, CsvToXlsxError> {
    validate_sheet_name(&opts.sheet_name)?;
    let styled = !opts.plain && !rows.is_empty();
    let inferred: Vec<Vec<CellValue>> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if opts.no_infer || i == 0 {
                r.iter().map(|c| CellValue::Text(c.clone())).collect()
            } else {
                r.iter().map(|c| infer(c)).collect()
            }
        })
        .collect();
    let max_cols = rows.iter().map(Vec::len).max().unwrap_or(0);

    let mut sheet_data = String::new();
    for (i, irow) in inferred.iter().enumerate() {
        let row_no = i + 1;
        sheet_data.push_str(&format!("<row r=\"{row_no}\">"));
        for (col, value) in irow.iter().enumerate() {
            let header_style = styled && i == 0;
            if let Some(xml) = cell_xml(col, row_no, value, header_style) {
                sheet_data.push_str(&xml);
            }
        }
        sheet_data.push_str("</row>");
    }

    let dim = if max_cols > 0 && !rows.is_empty() {
        Some(format!("A1:{}{}", col_letter(max_cols), rows.len()))
    } else {
        None
    };
    let dimension = dim
        .as_deref()
        .map(|d| format!("<dimension ref=\"{d}\"/>"))
        .unwrap_or_default();
    let views = if styled {
        "<sheetViews><sheetView workbookViewId=\"0\">\
         <pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/>\
         <selection pane=\"bottomLeft\" activeCell=\"A2\" sqref=\"A2\"/>\
         </sheetView></sheetViews>"
            .to_string()
    } else {
        String::new()
    };
    let cols = if styled {
        let mut s = String::from("<cols>");
        for (i, w) in column_widths(rows).iter().enumerate() {
            let n = i + 1;
            s.push_str(&format!(
                "<col min=\"{n}\" max=\"{n}\" width=\"{w}\" customWidth=\"1\"/>"
            ));
        }
        s.push_str("</cols>");
        s
    } else {
        String::new()
    };
    let filter = dim
        .as_deref()
        .filter(|_| styled)
        .map(|d| format!("<autoFilter ref=\"{d}\"/>"))
        .unwrap_or_default();

    let sheet = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <worksheet xmlns=\"{NS_S}\">{dimension}{views}\
         <sheetFormat defaultRowHeight=\"15\"/>{cols}\
         <sheetData>{sheet_data}</sheetData>{filter}</worksheet>"
    );
    let workbook = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <workbook xmlns=\"{NS_S}\" xmlns:r=\"{NS_PKG_REL}\">\
         <sheets><sheet name=\"{}\" sheetId=\"1\" r:id=\"rId1\"/></sheets>\
         </workbook>",
        xml_escape(&opts.sheet_name)
    );
    let content_types = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
         <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
         <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
         </Types>"
    );
    let root_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Relationships xmlns=\"{NS_PKG_REL}\">\
         <Relationship Id=\"rId1\" Type=\"{NS_OFFICE_DOC}/officeDocument\" Target=\"xl/workbook.xml\"/>\
         </Relationships>"
    );
    let wb_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Relationships xmlns=\"{NS_PKG_REL}\">\
         <Relationship Id=\"rId1\" Type=\"{NS_OFFICE_DOC}/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
         <Relationship Id=\"rId2\" Type=\"{NS_OFFICE_DOC}/styles\" Target=\"styles.xml\"/>\
         </Relationships>"
    );

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let zopts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (part, body) in [
            ("[Content_Types].xml", content_types.as_str()),
            ("_rels/.rels", root_rels.as_str()),
            ("xl/workbook.xml", workbook.as_str()),
            ("xl/_rels/workbook.xml.rels", wb_rels.as_str()),
            ("xl/styles.xml", styles_xml()),
            ("xl/worksheets/sheet1.xml", sheet.as_str()),
        ] {
            if let Err(e) = zip.start_file(part, zopts) {
                return Err(CsvToXlsxError::XlsxBuild(e.to_string()));
            }
            if let Err(e) = zip.write_all(body.as_bytes()) {
                return Err(CsvToXlsxError::XlsxBuild(e.to_string()));
            }
        }
        if let Err(e) = zip.finish() {
            return Err(CsvToXlsxError::XlsxBuild(e.to_string()));
        }
    }
    Ok(buf.into_inner())
}

/// Decode, parse, and convert in-memory CSV bytes (pure seam).
pub fn convert_bytes(
    csv_data: &[u8],
    opts: &CsvToXlsxOptions,
) -> Result<ConversionReport, CsvToXlsxError> {
    let text = decode_csv_bytes(csv_data, opts.encoding)?;
    let rows = parse_csv(&text, opts.delimiter)?;
    let xlsx = build_workbook(&rows, opts)?;
    Ok(ConversionReport {
        sheet: opts.sheet_name.clone(),
        rows: rows.len(),
        xlsx,
    })
}

/// Read `input`, convert, write `output` (executor seam; missing parent
/// directories are an [`CsvToXlsxError::Io`] error naming the path, like
/// upstream's plain `open`).
pub fn convert_file(
    input: &Path,
    output: &Path,
    opts: &CsvToXlsxOptions,
) -> Result<ConvertedFile, CsvToXlsxError> {
    let data = std::fs::read(input)
        .map_err(|e| CsvToXlsxError::Io(input.display().to_string(), e.to_string()))?;
    let report = convert_bytes(&data, opts)?;
    std::fs::write(output, &report.xlsx)
        .map_err(|e| CsvToXlsxError::Io(output.display().to_string(), e.to_string()))?;
    Ok(ConvertedFile {
        sheet: report.sheet,
        rows: report.rows,
    })
}
