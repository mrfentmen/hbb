//! One sheet of an `.xlsx` workbook exported to CSV.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/xlsx_to_csv.py`
//! @ `a6d60ed` (69 LOC). Upstream uses `openpyxl` (`load_workbook`,
//! `iter_rows(values_only=True)`, `csv.writer`); this port reads the OOXML
//! parts directly with the crate's existing `zip` + `roxmltree` + `chrono`
//! stack (same approach as `read_extract::extract_xlsx`), so no new
//! dependency was needed and `Cargo.toml` is untouched.
//!
//! Upstream `to_text` mapping (preserved exactly):
//! - `None` becomes an empty field;
//! - a `datetime` at midnight becomes a bare `YYYY-MM-DD` date;
//! - other `datetime`/`date`/`time` values use ISO format;
//! - booleans use Python `str` casing (`True`/`False`);
//! - numbers use their stored text (`7`, `1500.5`).
//!
//! DOCUMENTED DIVERGENCES:
//! - Active sheet: upstream `wb.active` (the `activeTab` view); the port
//!   reads `activeTab` from `xl/workbook.xml` and falls back to the first
//!   sheet. Hidden state never excludes a sheet here (upstream exports the
//!   active sheet even when hidden; only `read_extract` skips hidden).
//! - Dates: `openpyxl` types cells via number formats; the port replays
//!   that rule (builtin date `numFmtId`s plus a format-code scan on
//!   `xl/styles.xml`). A workbook without `styles.xml` yields raw serials,
//!   same as `openpyxl` with `guess_types` disabled.
//! - CSV dialect: `csv.writer` defaults (`\r\n` terminator, minimal
//!   quoting, `""` escapes) are reproduced byte-for-byte.
//! - Errors: upstream prints `{"ok": false, ...}` to stderr and exits 1;
//!   the library returns [`XlsxToCsvError`] and offers [`error_json`]
//!   for the same shape.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::Path;

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// Builtin ECMA-376 date/time `numFmtId`s (14-22, 27-36, 45-47, 50, 57).
const BUILTIN_DATE_FMT_IDS: [u32; 24] = [
    14, 15, 16, 17, 18, 19, 20, 21, 22, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 45, 46, 47, 50,
    57,
];

/// Output encoding. Upstream `--encoding` defaults to `utf-8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CsvEncoding {
    /// Plain UTF-8, no prefix.
    #[default]
    Utf8,
    /// UTF-8 with a BOM prefix (`utf-8-sig`).
    Utf8Sig,
}

/// Parse `--encoding`. Accepts `utf-8`/`utf8` and `utf-8-sig`/`utf8-sig`
/// (case-insensitive, `-`/`_` interchangeable).
pub fn parse_encoding(name: &str) -> Result<CsvEncoding, XlsxToCsvError> {
    let norm: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == '_' { '-' } else { c })
        .collect();
    match norm.as_str() {
        "utf-8" | "utf8" => Ok(CsvEncoding::Utf8),
        "utf-8-sig" | "utf8-sig" => Ok(CsvEncoding::Utf8Sig),
        _ => Err(XlsxToCsvError::UnsupportedEncoding(name.to_string())),
    }
}

/// Export options mirroring the upstream CLI flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XlsxToCsvOptions {
    /// `--sheet`: sheet name, or `None` for the active sheet.
    pub sheet: Option<String>,
    /// `--encoding` (default UTF-8).
    pub encoding: CsvEncoding,
    /// `--delimiter` (default `,`; exactly one character).
    pub delimiter: char,
    /// `--data-only`: cached formula results instead of formula strings.
    pub data_only: bool,
}

impl Default for XlsxToCsvOptions {
    fn default() -> Self {
        Self {
            sheet: None,
            encoding: CsvEncoding::Utf8,
            delimiter: ',',
            data_only: false,
        }
    }
}

impl XlsxToCsvOptions {
    /// Validate `--delimiter`: `csv.writer` requires a 1-character string.
    pub fn parse_delimiter(raw: &str) -> Result<char, XlsxToCsvError> {
        let mut chars = raw.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Ok(c),
            _ => Err(XlsxToCsvError::BadDelimiter(raw.to_string())),
        }
    }
}

/// Typed failure for every export stage. Messages carry paths and sheet
/// names only, never file content.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum XlsxToCsvError {
    /// `--delimiter` was not exactly one character.
    #[error("delimiter must be a single character")]
    BadDelimiter(String),
    /// `--encoding` is not one this exporter writes.
    #[error("unsupported encoding: {0}")]
    UnsupportedEncoding(String),
    /// Input is not a readable zip (upstream: `BadZipFile` from openpyxl).
    #[error("not a valid XLSX file: {0}")]
    NotXlsx(String),
    /// A required OOXML part is missing or malformed.
    #[error("malformed XLSX part {0}: {1}")]
    MalformedPart(String, String),
    /// `--sheet` names no sheet in the workbook (upstream: `KeyError`).
    #[error("no sheet named '{0}'")]
    SheetNotFound(String),
    /// The workbook declares no sheets at all.
    #[error("workbook has no sheets")]
    NoSheets,
    /// Filesystem failure reading the input or writing the output.
    #[error("io error at {0}: {1}")]
    Io(String, String),
}

/// Successful export: selected sheet, row count, encoded CSV bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    /// `ws.title` of the exported sheet.
    pub sheet: String,
    /// Rows written (the upstream `count`).
    pub rows: usize,
    /// CSV bytes including any BOM.
    pub csv: Vec<u8>,
}

/// `{"ok": true, "output": ..., "sheet": ..., "rows": ...}` (upstream
/// stdout on success; key order preserved).
pub fn success_json(output: &str, sheet: &str, rows: usize) -> String {
    serde_json::json!({"ok": true, "output": output, "sheet": sheet, "rows": rows}).to_string()
}

/// `{"ok": false, "error": ...}` (upstream stderr on failure).
pub fn error_json(err: &XlsxToCsvError) -> String {
    serde_json::json!({"ok": false, "error": err.to_string()}).to_string()
}

/// Quote one CSV field with `csv.writer` QUOTE_MINIMAL rules.
fn quote_field(field: &str, delimiter: char) -> String {
    let needs = field.chars().any(|c| {
        c == delimiter || c == '"' || c == '\n' || c == '\r'
    });
    if needs {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Render rows with `\r\n` terminators (the `csv.writer` default).
pub fn render_csv(rows: &[Vec<String>], delimiter: char) -> String {
    let mut out = String::new();
    for row in rows {
        let line: Vec<String> = row.iter().map(|f| quote_field(f, delimiter)).collect();
        out.push_str(&line.join(&delimiter.to_string()));
        out.push_str("\r\n");
    }
    out
}

/// Excel serial date (days since 1899-12-30, fractional time) to ISO text.
/// Midnight serials become a bare date (upstream `to_text`); a zero day
/// with a time becomes a bare time; anything out of range returns `None`.
fn serial_to_iso(serial: f64) -> Option<String> {
    if !serial.is_finite() || serial < 0.0 || serial > 2_958_465.0 {
        return None;
    }
    let days = serial.floor() as i64;
    let secs = ((serial - serial.floor()) * 86_400.0).round() as i64;
    let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?;
    let date = base.checked_add_days(chrono::Days::new(days as u64))?;
    if secs == 0 {
        return Some(date.format("%Y-%m-%d").to_string());
    }
    if days == 0 {
        let time = chrono::NaiveTime::from_num_seconds_from_midnight_opt(
            secs.rem_euclid(86_400) as u32,
            0,
        )?;
        return Some(time.format("%H:%M:%S").to_string());
    }
    let time =
        chrono::NaiveTime::from_num_seconds_from_midnight_opt(secs.rem_euclid(86_400) as u32, 0)?;
    Some(
        chrono::NaiveDateTime::new(date, time)
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string(),
    )
}

/// True when a number-format code marks a date/time cell. Quoted literals,
/// bracket blocks (`[Red]`, `[h]`), and locale prefixes are ignored first.
fn is_date_format_code(code: &str) -> bool {
    let mut stripped = String::with_capacity(code.len());
    let mut chars = code.chars().peekable();
    let mut in_quote = false;
    while let Some(c) = chars.next() {
        if in_quote {
            if c == '"' {
                in_quote = false;
            }
            continue;
        }
        match c {
            '"' => in_quote = true,
            '[' => {
                while let Some(b) = chars.next() {
                    if b == ']' {
                        break;
                    }
                }
            }
            _ => stripped.push(c),
        }
    }
    // One `;`-section is enough: date tokens in any section mark a date.
    let section = stripped.split(';').next().unwrap_or("");
    let lower = section.to_ascii_lowercase();
    // Elapsed-time tokens (`[h]` removed above) and AM/PM markers.
    if lower.contains("am/pm") || lower.contains("a/p") {
        return true;
    }
    let has_ymd = lower.contains('y') || lower.contains('d');
    // `m` alone is ambiguous (month vs minute); trust it only beside
    // other date/time tokens.
    let has_m = lower.contains('m');
    let has_hs = lower.contains('h') || lower.contains('s');
    has_ymd || (has_m && has_hs)
}

struct SheetRef {
    name: String,
    target: String,
}

fn col_index(cell_ref: &str) -> usize {
    let mut idx = 0usize;
    for ch in cell_ref.chars() {
        if !ch.is_ascii_alphabetic() {
            break;
        }
        idx = idx * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize) + 1;
    }
    idx.saturating_sub(1)
}

fn read_part<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Option<Vec<u8>>, XlsxToCsvError> {
    match zip.by_name(name) {
        Ok(mut f) => {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).map_err(|e| {
                XlsxToCsvError::MalformedPart(name.to_string(), e.to_string())
            })?;
            Ok(Some(buf))
        }
        Err(_) => Ok(None),
    }
}

fn parse_sheet_refs(workbook_xml: &str) -> Result<(Vec<SheetRef>, usize), XlsxToCsvError> {
    let doc = roxmltree::Document::parse(workbook_xml)
        .map_err(|e| XlsxToCsvError::MalformedPart("xl/workbook.xml".to_string(), e.to_string()))?;
    let mut sheets = Vec::new();
    for node in doc.descendants().filter(|n| {
        n.is_element() && n.tag_name().namespace() == Some(NS_S) && n.tag_name().name() == "sheet"
    }) {
        sheets.push(SheetRef {
            name: node.attribute("name").unwrap_or("Sheet").to_string(),
            target: node.attribute((NS_R, "id")).unwrap_or("").to_string(),
        });
    }
    let active = doc
        .descendants()
        .find(|n| {
            n.is_element()
                && n.tag_name().namespace() == Some(NS_S)
                && n.tag_name().name() == "workbookView"
        })
        .and_then(|n| n.attribute("activeTab"))
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    Ok((sheets, active))
}

fn parse_rels(rels_xml: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(doc) = roxmltree::Document::parse(rels_xml) else {
        return out;
    };
    for rel in doc.descendants().filter(|n| {
        n.is_element()
            && n.tag_name().namespace() == Some(NS_PKG_REL)
            && n.tag_name().name() == "Relationship"
    }) {
        if let (Some(id), Some(target)) = (rel.attribute("Id"), rel.attribute("Target")) {
            out.insert(id.to_string(), target.to_string());
        }
    }
    out
}

/// `numFmtId -> is-date` from `xl/styles.xml`; absent styles mean no dates.
fn parse_date_formats(styles_xml: Option<&str>) -> HashMap<u32, bool> {
    let mut out = HashMap::new();
    let Some(xml) = styles_xml else {
        return out;
    };
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return out;
    };
    let mut codes: HashMap<u32, String> = HashMap::new();
    for fmt in doc.descendants().filter(|n| {
        n.is_element() && n.tag_name().namespace() == Some(NS_S) && n.tag_name().name() == "numFmt"
    }) {
        if let (Some(id), Some(code)) = (
            fmt.attribute("numFmtId").and_then(|v| v.parse::<u32>().ok()),
            fmt.attribute("formatCode"),
        ) {
            codes.insert(id, code.to_string());
        }
    }
    let mut xfs: Vec<u32> = Vec::new();
    if let Some(cell_xfs) = doc.descendants().find(|n| {
        n.is_element()
            && n.tag_name().namespace() == Some(NS_S)
            && n.tag_name().name() == "cellXfs"
    }) {
        for xf in cell_xfs.children().filter(|n| {
            n.is_element()
                && n.tag_name().namespace() == Some(NS_S)
                && n.tag_name().name() == "xf"
        }) {
            xfs.push(
                xf.attribute("numFmtId")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0),
            );
        }
    }
    for (index, fmt_id) in xfs.iter().enumerate() {
        let is_date = BUILTIN_DATE_FMT_IDS.contains(fmt_id)
            || codes.get(fmt_id).is_some_and(|c| is_date_format_code(c));
        out.insert(index as u32, is_date);
    }
    out
}

fn shared_strings(shared_xml: Option<Vec<u8>>) -> Vec<String> {
    let Some(bytes) = shared_xml else {
        return Vec::new();
    };
    let Ok(text) = String::from_utf8(bytes) else {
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

/// Decode one `<c>` cell to its CSV field text (upstream `to_text`).
fn cell_text(
    cell: roxmltree::Node,
    shared: &[String],
    date_styles: &HashMap<u32, bool>,
    data_only: bool,
) -> String {
    let typ = cell.attribute("t").unwrap_or("");
    let formula = cell
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "f")
        .and_then(|f| f.text())
        .unwrap_or("")
        .to_string();
    let has_formula = cell
        .children()
        .any(|n| n.is_element() && n.tag_name().name() == "f");
    // Formula cells without --data-only yield the formula string itself.
    if has_formula && !data_only {
        return format!("={formula}");
    }
    let value = cell
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "v")
        .and_then(|v| v.text())
        .unwrap_or("")
        .to_string();
    match typ {
        "s" => value
            .parse::<usize>()
            .ok()
            .and_then(|i| shared.get(i).cloned())
            .unwrap_or_default(),
        "inlineStr" => cell
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "is")
            .map(|is_node| {
                is_node
                    .descendants()
                    .filter(|n| n.is_element() && n.tag_name().name() == "t")
                    .filter_map(|t| t.text())
                    .collect::<String>()
            })
            .unwrap_or_default(),
        "b" => {
            if matches!(value.trim(), "1" | "true" | "TRUE") {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        "e" => value,
        // `t="str"`: cached formula string result.
        "str" => value,
        _ => {
            if value.is_empty() {
                return String::new();
            }
            let is_date = cell
                .attribute("s")
                .and_then(|v| v.parse::<u32>().ok())
                .and_then(|i| date_styles.get(&i).copied())
                .unwrap_or(false);
            if is_date {
                if let Ok(serial) = value.parse::<f64>() {
                    if let Some(iso) = serial_to_iso(serial) {
                        return iso;
                    }
                }
            }
            value
        }
    }
}

fn sheet_rows(
    sheet_xml: &str,
    shared: &[String],
    date_styles: &HashMap<u32, bool>,
    data_only: bool,
) -> Result<Vec<Vec<String>>, XlsxToCsvError> {
    let doc = roxmltree::Document::parse(sheet_xml).map_err(|e| {
        XlsxToCsvError::MalformedPart("worksheet".to_string(), e.to_string())
    })?;
    let mut rows: Vec<Vec<String>> = Vec::new();
    for row in doc.descendants().filter(|n| {
        n.is_element() && n.tag_name().namespace() == Some(NS_S) && n.tag_name().name() == "row"
    }) {
        let mut cells: HashMap<usize, String> = HashMap::new();
        let mut max_col: isize = -1;
        for cell in row.children().filter(|n| {
            n.is_element()
                && n.tag_name().namespace() == Some(NS_S)
                && n.tag_name().name() == "c"
        }) {
            let col = match cell.attribute("r") {
                Some(r) if !r.is_empty() => col_index(r),
                _ => (max_col + 1).max(0) as usize,
            };
            cells.insert(col, cell_text(cell, shared, date_styles, data_only));
            max_col = max_col.max(col as isize);
        }
        if max_col >= 0 {
            rows.push(
                (0..=max_col as usize)
                    .map(|i| cells.get(&i).cloned().unwrap_or_default())
                    .collect(),
            );
        } else {
            rows.push(Vec::new());
        }
    }
    while rows.last().is_some_and(|r| r.iter().all(|v| v.is_empty())) {
        rows.pop();
    }
    Ok(rows)
}

/// Export one sheet from in-memory XLSX bytes (pure seam; no filesystem).
pub fn export_bytes(
    xlsx: &[u8],
    opts: &XlsxToCsvOptions,
) -> Result<ExportReport, XlsxToCsvError> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(xlsx))
        .map_err(|e| XlsxToCsvError::NotXlsx(e.to_string()))?;
    let names: Vec<String> = zip.file_names().map(|s| s.to_string()).collect();
    let has = |suffix: &str| names.iter().any(|n| n == suffix);
    if !has("xl/workbook.xml") {
        return Err(XlsxToCsvError::NotXlsx(
            "missing xl/workbook.xml".to_string(),
        ));
    }
    let wb_bytes = read_part(&mut zip, "xl/workbook.xml")?
        .ok_or_else(|| XlsxToCsvError::NotXlsx("missing xl/workbook.xml".to_string()))?;
    let wb_text = String::from_utf8_lossy(&wb_bytes).into_owned();
    let (sheets, active_tab) = parse_sheet_refs(&wb_text)?;
    if sheets.is_empty() {
        return Err(XlsxToCsvError::NoSheets);
    }
    let index = match &opts.sheet {
        Some(want) => sheets
            .iter()
            .position(|s| s.name == *want)
            .ok_or_else(|| XlsxToCsvError::SheetNotFound(want.clone()))?,
        None => {
            if active_tab < sheets.len() {
                active_tab
            } else {
                0
            }
        }
    };
    let rels_bytes = read_part(&mut zip, "xl/_rels/workbook.xml.rels")?;
    let rels = rels_bytes
        .as_ref()
        .and_then(|b| String::from_utf8(b.clone()).ok())
        .map(|t| parse_rels(&t))
        .unwrap_or_default();
    let target = rels
        .get(&sheets[index].target)
        .cloned()
        .unwrap_or_default();
    let part = if target.is_empty() {
        format!("xl/worksheets/sheet{}.xml", index + 1)
    } else {
        let t = target.trim_start_matches('/');
        if t.starts_with("xl/") {
            t.to_string()
        } else {
            format!("xl/{t}")
        }
    };
    let sheet_bytes = read_part(&mut zip, &part)?.ok_or_else(|| {
        XlsxToCsvError::MalformedPart(part.clone(), "sheet part missing".to_string())
    })?;
    let sheet_xml = String::from_utf8(sheet_bytes)
        .map_err(|e| XlsxToCsvError::MalformedPart(part.clone(), e.to_string()))?;
    let shared_bytes = read_part(&mut zip, "xl/sharedStrings.xml")?;
    let shared = shared_strings(shared_bytes);
    let styles_bytes = read_part(&mut zip, "xl/styles.xml")?;
    let styles_text = styles_bytes
        .as_ref()
        .and_then(|b| String::from_utf8(b.clone()).ok());
    let date_styles = parse_date_formats(styles_text.as_deref());
    let rows = sheet_rows(&sheet_xml, &shared, &date_styles, opts.data_only)?;
    let mut csv = render_csv(&rows, opts.delimiter).into_bytes();
    if opts.encoding == CsvEncoding::Utf8Sig {
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(&csv);
        csv = with_bom;
    }
    Ok(ExportReport {
        sheet: sheets[index].name.clone(),
        rows: rows.len(),
        csv,
    })
}

/// Read `input`, export, write `output` (creates parent dirs like upstream's
/// plain `open(..., "w")` on an existing path; missing parents are an `Io`
/// error naming the path).
pub fn export_file(
    input: &Path,
    output: &Path,
    opts: &XlsxToCsvOptions,
) -> Result<ExportReport, XlsxToCsvError> {
    let data = std::fs::read(input).map_err(|e| {
        XlsxToCsvError::Io(input.display().to_string(), e.to_string())
    })?;
    let report = export_bytes(&data, opts)?;
    std::fs::write(output, &report.csv).map_err(|e| {
        XlsxToCsvError::Io(output.display().to_string(), e.to_string())
    })?;
    Ok(report)
}
