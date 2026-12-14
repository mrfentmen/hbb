//! Create an `.xlsx` workbook from a JSON spec.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/xlsx_create.py`
//! @ a6d60ed (259 LOC, ported 1:1 on observable behavior).
//!
//! The spec shape mirrors upstream exactly: `full_calc_on_load`,
//! `defined_names`, and `sheets` with `rows` (scalars or cell objects),
//! `cells` sparse overrides, `column_widths`, `row_heights`, `merges`,
//! `freeze_panes`, `autofilter`, `conditional_formats`, `charts`,
//! `validations`, `tables`, and `protection`. Cell objects accept `value`
//! with `type` `"date"`/`"datetime"`, `formula` (leading `=` optional),
//! `hyperlink`, `note` (text or `{text, author}`), `format`, `bold`,
//! `italic`, `font_size`, `font_color`, `fill`, `border` (`thin`/`medium`/
//! `thick`), `align`, `valign`, and `wrap`.
//!
//! DIVERGENCES (same names as upstream functions where they exist):
//! - `openpyxl` is replaced by a minimal OOXML writer over `zip`
//!   (deflate, already a workspace dependency). Strings use `inlineStr`
//!   so no `sharedStrings` part is needed; the `read_extract` XLSX reader
//!   decodes `inlineStr`, `s`, `b`, and `e` cells, so round-trips hold.
//! - `parse_typed` uses `chrono::NaiveDate`/`NaiveDateTime` ISO parsing and
//!   Excel 1900 serials (with the Lotus 1900-leap bug) instead of Python
//!   `date.fromisoformat`. The serial, not the ISO text, is stored.
//! - `apply_cell` builds an in-memory `Cell` + `StyleKey`; `openpyxl`
//!   style objects become deduped `styles.xml` entries. `Hyperlink` style
//!   is the blue underlined font (`FF0563C1`). A custom `format` becomes
//!   a `numFmt` id >= 164.
//! - Sheet protection passwords use the ECMA-376 rotate-XOR hash, the same
//!   algorithm `openpyxl` stores in `sheetProtection/@password`.
//! - `main(argv)` CLI parsing (argparse, stdin `-`, JSON summary on stdout,
//!   error JSON on stderr) is the library seam `create_xlsx_from_spec_json`
//!   plus `summary_json`; the binary wrapper lives outside this crate.
//! - Dates without an explicit `format` default to `yyyy-mm-dd`
//!   (`datetime` to `yyyy-mm-dd hh:mm:ss`), matching `openpyxl` assigning a
//!   date number format on date-typed cells.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};
use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, Timelike};
use serde_json::Value;
use thiserror::Error;

/// Errors for spec validation and workbook writing.
#[derive(Debug, Error)]
pub enum XlsxCreateError {
    #[error("invalid spec: {0}")]
    InvalidSpec(String),
    #[error("invalid column {0:?}")]
    InvalidColumn(String),
    #[error("invalid range {0:?}")]
    InvalidRange(String),
    #[error("invalid cell coordinate {0:?}")]
    InvalidCoord(String),
    #[error("invalid date {0:?}: {1}")]
    InvalidDate(String, String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

/// A typed cell value after `parse_typed`.
#[derive(Debug, Clone, PartialEq)]
pub enum CellValue {
    Empty,
    Bool(bool),
    Number(f64),
    Text(String),
    Date(NaiveDate),
    DateTime(NaiveDateTime),
    Formula(String),
}

/// A cell note/comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    pub author: String,
}

/// An in-memory cell: value plus presentation.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub value: CellValue,
    pub number_format: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub font_size: Option<f64>,
    pub font_color: Option<String>,
    pub fill: Option<String>,
    pub border: Option<String>,
    pub align: Option<String>,
    pub valign: Option<String>,
    pub wrap: bool,
    pub hyperlink: Option<String>,
    pub note: Option<Note>,
    pub locked: Option<bool>,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            value: CellValue::Empty,
            number_format: None,
            bold: false,
            italic: false,
            font_size: None,
            font_color: None,
            fill: None,
            border: None,
            align: None,
            valign: None,
            wrap: false,
            hyperlink: None,
            note: None,
            locked: None,
        }
    }
}

/// `openpyxl.utils.column_index_from_string`: `A` -> 1 (1-based).
pub fn column_index_from_string(col: &str) -> Result<u32, XlsxCreateError> {
    let t = col.trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err(XlsxCreateError::InvalidColumn(col.to_string()));
    }
    let mut idx: u32 = 0;
    for ch in t.chars() {
        let v = (ch.to_ascii_uppercase() as u32) - ('A' as u32) + 1;
        idx = idx
            .checked_mul(26)
            .and_then(|n| n.checked_add(v))
            .ok_or_else(|| XlsxCreateError::InvalidColumn(col.to_string()))?;
    }
    if idx == 0 || idx > 16384 {
        return Err(XlsxCreateError::InvalidColumn(col.to_string()));
    }
    Ok(idx)
}

/// 1-based index to column letters: 1 -> `A`.
pub fn col_letter(mut idx: u32) -> String {
    let mut out = String::new();
    while idx > 0 {
        let r = (idx - 1) % 26;
        out.insert(0, (b'A' + r as u8) as char);
        idx = (idx - 1) / 26;
    }
    out
}

/// `A1` style coordinate from 1-based column and row.
pub fn cell_coordinate(col: u32, row: u32) -> String {
    format!("{}{}", col_letter(col), row)
}

/// Split `[$]COL[$]ROW` into 1-based `(col, row)`.
pub fn split_coord(coord: &str) -> Result<(u32, u32), XlsxCreateError> {
    let t = coord.trim().replace('$', "");
    let mut letters = String::new();
    let mut digits = String::new();
    for ch in t.chars() {
        if ch.is_ascii_alphabetic() && digits.is_empty() {
            letters.push(ch);
        } else if ch.is_ascii_digit() {
            digits.push(ch);
        } else {
            return Err(XlsxCreateError::InvalidCoord(coord.to_string()));
        }
    }
    if letters.is_empty() || digits.is_empty() {
        return Err(XlsxCreateError::InvalidCoord(coord.to_string()));
    }
    let col = column_index_from_string(&letters)
        .map_err(|_| XlsxCreateError::InvalidCoord(coord.to_string()))?;
    let row: u32 = digits
        .parse()
        .map_err(|_| XlsxCreateError::InvalidCoord(coord.to_string()))?;
    if row == 0 || row > 1048576 {
        return Err(XlsxCreateError::InvalidCoord(coord.to_string()));
    }
    Ok((col, row))
}

fn strip_sheet_prefix(range: &str) -> &str {
    match range.rfind('!') {
        Some(i) => range[i + 1..].trim(),
        None => range.trim(),
    }
}

/// `openpyxl.utils.range_boundaries`: returns 1-based
/// `(min_col, min_row, max_col, max_row)`. Accepts `$` markers and an
/// optional `Sheet!` prefix. A single cell yields a 1x1 range.
pub fn range_boundaries(range: &str) -> Result<(u32, u32, u32, u32), XlsxCreateError> {
    let body = strip_sheet_prefix(range).trim().replace('$', "");
    if body.is_empty() {
        return Err(XlsxCreateError::InvalidRange(range.to_string()));
    }
    let (start, end) = match body.split_once(':') {
        Some((a, b)) => (a.trim(), b.trim()),
        None => (body.as_str(), body.as_str()),
    };
    let (sc, sr) =
        split_coord(start).map_err(|_| XlsxCreateError::InvalidRange(range.to_string()))?;
    let (ec, er) =
        split_coord(end).map_err(|_| XlsxCreateError::InvalidRange(range.to_string()))?;
    Ok((sc.min(ec), sr.min(er), sc.max(ec), er.max(er)))
}

/// Upstream `apply_cell` formula rule: leading `=` optional, stored with `=`.
pub fn normalize_formula(raw: &str) -> String {
    if raw.starts_with('=') {
        raw.to_string()
    } else {
        format!("={raw}")
    }
}

/// Formula text for `<f>` storage (no leading `=`).
pub fn formula_for_xml(with_eq: &str) -> &str {
    with_eq.strip_prefix('=').unwrap_or(with_eq)
}

/// ECMA-376 sheet-protection password hash (`openpyxl` compatible).
pub fn hash_sheet_password(password: &str) -> String {
    let chars: Vec<u16> = password.encode_utf16().collect();
    let mut hash: u32 = 0;
    for &c in chars.iter().rev() {
        hash = (((hash >> 14) & 1) | ((hash << 1) & 0x7FFF)) ^ (c as u32);
    }
    hash = (((hash >> 14) & 1) | ((hash << 1) & 0x7FFF)) ^ (chars.len() as u32) ^ 0xCE4B;
    format!("{:04X}", hash & 0xFFFF)
}

fn normalize_argb(raw: &str) -> Result<String, XlsxCreateError> {
    let t = raw.trim().trim_start_matches('#').to_uppercase();
    if !(t.len() == 6 || t.len() == 8) || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(XlsxCreateError::InvalidSpec(format!(
            "invalid hex RGB {raw:?}"
        )));
    }
    if t.len() == 6 {
        Ok(format!("FF{t}"))
    } else {
        Ok(t)
    }
}

fn excel_serial_date(d: NaiveDate) -> f64 {
    let base = NaiveDate::from_ymd_opt(1899, 12, 31).expect("base");
    let mut days = (d - base).num_days() as f64;
    // Lotus 1900-leap bug: serial 60 is the phantom 1900-02-29.
    if d >= NaiveDate::from_ymd_opt(1900, 3, 1).expect("cut") {
        days += 1.0;
    }
    days
}

fn excel_serial_datetime(dt: NaiveDateTime) -> f64 {
    excel_serial_date(dt.date())
        + (dt.time().num_seconds_from_midnight() as f64) / 86400.0
        + (dt.time().nanosecond() as f64) / 86_400_000_000_000.0
}

/// `parse_typed`: `date`/`datetime` hints parse ISO strings, else JSON passthrough.
pub fn parse_typed(value: &Value, type_hint: Option<&str>) -> Result<CellValue, XlsxCreateError> {
    match (type_hint, value) {
        (Some("date"), Value::String(s)) => NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
            .map(CellValue::Date)
            .map_err(|e| XlsxCreateError::InvalidDate(s.clone(), e.to_string())),
        (Some("datetime"), Value::String(s)) => {
            let t = s.trim();
            // Accept `T` or space separators, with optional fractional seconds.
            let fmts = [
                "%Y-%m-%dT%H:%M:%S%.f",
                "%Y-%m-%dT%H:%M:%S",
                "%Y-%m-%d %H:%M:%S%.f",
                "%Y-%m-%d %H:%M:%S",
                "%Y-%m-%dT%H:%M",
                "%Y-%m-%d",
            ];
            for f in fmts {
                if let Ok(dt) = NaiveDateTime::parse_from_str(t, f) {
                    return Ok(CellValue::DateTime(dt));
                }
                if f == "%Y-%m-%d" {
                    if let Ok(d) = NaiveDate::parse_from_str(t, f) {
                        if let Some(midnight) = d.and_hms_opt(0, 0, 0) {
                            return Ok(CellValue::DateTime(midnight));
                        }
                    }
                }
            }
            Err(XlsxCreateError::InvalidDate(
                t.to_string(),
                "unparseable datetime".to_string(),
            ))
        }
        (_, Value::Null) => Ok(CellValue::Empty),
        (_, Value::Bool(b)) => Ok(CellValue::Bool(*b)),
        (_, Value::Number(n)) => n
            .as_f64()
            .map(CellValue::Number)
            .ok_or_else(|| XlsxCreateError::InvalidSpec(format!("bad number {n}"))),
        (_, Value::String(s)) => Ok(CellValue::Text(s.clone())),
        _ => Err(XlsxCreateError::InvalidSpec(
            "cell value must be scalar or cell object".to_string(),
        )),
    }
}

fn get_bool(obj: &serde_json::Map<String, Value>, key: &str) -> Result<bool, XlsxCreateError> {
    match obj.get(key) {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(other) => Err(XlsxCreateError::InvalidSpec(format!(
            "{key} must be boolean, got {other}"
        ))),
    }
}

fn get_opt_string(
    obj: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<String>, XlsxCreateError> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(other) => Err(XlsxCreateError::InvalidSpec(format!(
            "{key} must be a string, got {other}"
        ))),
    }
}

/// Upstream `apply_cell` on a JSON cell spec (dict or scalar).
pub fn parse_cell(json: &Value) -> Result<Cell, XlsxCreateError> {
    if !json.is_object() {
        return Ok(Cell {
            value: parse_typed(json, None)?,
            ..Default::default()
        });
    }
    let obj = json.as_object().expect("object");
    let mut cell = Cell::default();
    if let Some(f) = obj.get("formula") {
        let s = f
            .as_str()
            .ok_or_else(|| XlsxCreateError::InvalidSpec("formula must be a string".to_string()))?;
        cell.value = CellValue::Formula(normalize_formula(s.trim()));
    } else if let Some(v) = obj.get("value") {
        let hint = obj.get("type").and_then(|t| t.as_str());
        cell.value = parse_typed(v, hint)?;
        // `openpyxl` shows date cells with a date format when none is given.
        if cell.number_format.is_none() {
            match (&cell.value, hint) {
                (CellValue::Date(_), Some("date")) => {
                    cell.number_format = Some("yyyy-mm-dd".to_string());
                }
                (CellValue::DateTime(_), Some("datetime")) => {
                    cell.number_format = Some("yyyy-mm-dd hh:mm:ss".to_string());
                }
                _ => {}
            }
        }
    }
    if let Some(h) = obj.get("hyperlink") {
        let s = h.as_str().ok_or_else(|| {
            XlsxCreateError::InvalidSpec("hyperlink must be a string".to_string())
        })?;
        cell.hyperlink = Some(s.to_string());
        if matches!(cell.value, CellValue::Empty) {
            cell.value = CellValue::Text(s.to_string());
        }
    }
    if let Some(n) = obj.get("note") {
        match n {
            Value::String(s) => {
                cell.note = Some(Note {
                    text: s.clone(),
                    author: "xlsx-skill".to_string(),
                });
            }
            Value::Object(m) => {
                let text = m
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let author = m
                    .get("author")
                    .and_then(|v| v.as_str())
                    .unwrap_or("xlsx-skill")
                    .to_string();
                cell.note = Some(Note { text, author });
            }
            _ => {
                return Err(XlsxCreateError::InvalidSpec(
                    "note must be text or {text, author}".to_string(),
                ))
            }
        }
    }
    if let Some(f) = obj.get("format") {
        let s = f
            .as_str()
            .ok_or_else(|| XlsxCreateError::InvalidSpec("format must be a string".to_string()))?;
        cell.number_format = Some(s.to_string());
    }
    cell.bold = get_bool(obj, "bold")?;
    cell.italic = get_bool(obj, "italic")?;
    if let Some(v) = obj.get("font_size") {
        let n = v.as_f64().ok_or_else(|| {
            XlsxCreateError::InvalidSpec("font_size must be a number".to_string())
        })?;
        cell.font_size = Some(n);
    }
    if let Some(s) = get_opt_string(obj, "font_color")? {
        cell.font_color = Some(normalize_argb(&s)?);
    }
    if let Some(s) = get_opt_string(obj, "fill")? {
        cell.fill = Some(normalize_argb(&s)?);
    }
    if let Some(s) = get_opt_string(obj, "border")? {
        match s.as_str() {
            "thin" | "medium" | "thick" => cell.border = Some(s),
            _ => {
                return Err(XlsxCreateError::InvalidSpec(format!(
                    "border must be thin|medium|thick, got {s:?}"
                )))
            }
        }
    }
    if let Some(s) = get_opt_string(obj, "align")? {
        match s.as_str() {
            "left" | "center" | "right" => cell.align = Some(s),
            _ => {
                return Err(XlsxCreateError::InvalidSpec(format!(
                    "align must be left|center|right, got {s:?}"
                )))
            }
        }
    }
    if let Some(s) = get_opt_string(obj, "valign")? {
        match s.as_str() {
            "top" | "center" | "bottom" => cell.valign = Some(s),
            _ => {
                return Err(XlsxCreateError::InvalidSpec(format!(
                    "valign must be top|center|bottom, got {s:?}"
                )))
            }
        }
    }
    cell.wrap = get_bool(obj, "wrap")?;
    Ok(cell)
}

fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn quote_sheet(name: &str) -> String {
    format!("'{}'", name.replace('\'', "''"))
}

fn qualify_ref(sheet: &str, range: &str) -> String {
    if range.contains('!') {
        range.to_string()
    } else {
        format!("{}!{}", quote_sheet(sheet), range)
    }
}

// ── styles ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct StyleKey {
    num_fmt: Option<String>,
    bold: bool,
    italic: bool,
    font_size_bits: Option<u64>,
    font_color: Option<String>,
    fill: Option<String>,
    border: Option<String>,
    align: Option<String>,
    valign: Option<String>,
    wrap: bool,
    locked: Option<bool>,
    hyperlink: bool,
}

impl StyleKey {
    fn of(cell: &Cell) -> Self {
        Self {
            num_fmt: cell.number_format.clone(),
            bold: cell.bold,
            italic: cell.italic,
            font_size_bits: cell.font_size.map(f64::to_bits),
            font_color: cell.font_color.clone(),
            fill: cell.fill.clone(),
            border: cell.border.clone(),
            align: cell.align.clone(),
            valign: cell.valign.clone(),
            wrap: cell.wrap,
            locked: cell.locked,
            hyperlink: cell.hyperlink.is_some(),
        }
    }
}

struct StylesBuilder {
    num_fmts: BTreeMap<String, u32>,
    fonts: Vec<String>,
    font_map: HashMap<String, usize>,
    fills: Vec<String>,
    fill_map: HashMap<String, usize>,
    borders: Vec<String>,
    border_map: HashMap<String, usize>,
    xfs: Vec<(StyleKey, String)>,
    xf_map: HashMap<StyleKey, usize>,
    dxfs: Vec<String>,
}

impl StylesBuilder {
    fn new() -> Self {
        let mut b = Self {
            num_fmts: BTreeMap::new(),
            fonts: Vec::new(),
            font_map: HashMap::new(),
            fills: Vec::new(),
            fill_map: HashMap::new(),
            borders: Vec::new(),
            border_map: HashMap::new(),
            xfs: Vec::new(),
            xf_map: HashMap::new(),
            dxfs: Vec::new(),
        };
        // Defaults: font 0, fill 0 (none), fill 1 (gray125), border 0, xf 0.
        b.fonts.push(
            "<font><sz val=\"11\"/><color theme=\"1\"/><name val=\"Calibri\"/><family val=\"2\"/></font>"
                .to_string(),
        );
        b.fills
            .push("<fill><patternFill patternType=\"none\"/></fill>".to_string());
        b.fills
            .push("<fill><patternFill patternType=\"gray125\"/></fill>".to_string());
        b.borders
            .push("<border><left/><right/><top/><bottom/><diagonal/></border>".to_string());
        let key = StyleKey {
            num_fmt: None,
            bold: false,
            italic: false,
            font_size_bits: None,
            font_color: None,
            fill: None,
            border: None,
            align: None,
            valign: None,
            wrap: false,
            locked: None,
            hyperlink: false,
        };
        b.xf_map.insert(key.clone(), 0);
        b.xfs.push((
            key,
            "<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>".to_string(),
        ));
        b
    }

    fn num_fmt_id(&mut self, fmt: &str) -> u32 {
        if let Some(id) = self.num_fmts.get(fmt) {
            return *id;
        }
        let id = 164 + self.num_fmts.len() as u32;
        self.num_fmts.insert(fmt.to_string(), id);
        id
    }

    fn font_id(&mut self, cell: &Cell) -> usize {
        let size = cell.font_size.unwrap_or(11.0);
        let default_size = (size - 11.0).abs() < f64::EPSILON;
        let color = if let Some(c) = &cell.font_color {
            Some(c.clone())
        } else if cell.hyperlink.is_some() {
            Some("FF0563C1".to_string())
        } else {
            None
        };
        let underline = cell.hyperlink.is_some();
        if !cell.bold && !cell.italic && default_size && color.is_none() && !underline {
            return 0;
        }
        let key = format!(
            "b={}|i={}|s={}|c={:?}|u={}",
            cell.bold, cell.italic, size, color, underline
        );
        if let Some(id) = self.font_map.get(&key) {
            return *id;
        }
        let mut xml = String::from("<font>");
        if cell.bold {
            xml.push_str("<b/>");
        }
        if cell.italic {
            xml.push_str("<i/>");
        }
        if underline {
            xml.push_str("<u val=\"single\"/>");
        }
        xml.push_str(&format!("<sz val=\"{size}\"/>"));
        match &color {
            Some(c) => xml.push_str(&format!("<color rgb=\"{c}\"/>")),
            None => xml.push_str("<color theme=\"1\"/>"),
        }
        xml.push_str("<name val=\"Calibri\"/><family val=\"2\"/></font>");
        let id = self.fonts.len();
        self.fonts.push(xml);
        self.font_map.insert(key, id);
        id
    }

    fn fill_id(&mut self, fill: &Option<String>) -> usize {
        match fill {
            None => 0,
            Some(argb) => {
                let key = format!("solid:{argb}");
                if let Some(id) = self.fill_map.get(&key) {
                    return *id;
                }
                let xml = format!(
                    "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"{argb}\"/><bgColor indexed=\"64\"/></patternFill></fill>"
                );
                let id = self.fills.len();
                self.fills.push(xml);
                self.fill_map.insert(key, id);
                id
            }
        }
    }

    fn border_id(&mut self, border: &Option<String>) -> usize {
        match border {
            None => 0,
            Some(style) => {
                let key = format!("all:{style}");
                if let Some(id) = self.border_map.get(&key) {
                    return *id;
                }
                let side = format!("<left style=\"{style}\"><color auto=\"1\"/></left><right style=\"{style}\"><color auto=\"1\"/></right><top style=\"{style}\"><color auto=\"1\"/></top><bottom style=\"{style}\"><color auto=\"1\"/></bottom>");
                let xml = format!("<border>{side}<diagonal/></border>");
                let id = self.borders.len();
                self.borders.push(xml);
                self.border_map.insert(key, id);
                id
            }
        }
    }

    fn xf_id(&mut self, cell: &Cell) -> usize {
        let key = StyleKey::of(cell);
        if let Some(id) = self.xf_map.get(&key) {
            return *id;
        }
        let num_fmt_id = match &cell.number_format {
            None => 0,
            Some(f) => self.num_fmt_id(f),
        };
        let font_id = self.font_id(cell);
        let fill_id = self.fill_id(&cell.fill);
        let border_id = self.border_id(&cell.border);
        let mut xml = format!(
            "<xf numFmtId=\"{num_fmt_id}\" fontId=\"{font_id}\" fillId=\"{fill_id}\" borderId=\"{border_id}\" xfId=\"0\""
        );
        if cell.number_format.is_some() {
            xml.push_str(" applyNumberFormat=\"1\"");
        }
        if font_id != 0 {
            xml.push_str(" applyFont=\"1\"");
        }
        if fill_id != 0 {
            xml.push_str(" applyFill=\"1\"");
        }
        if border_id != 0 {
            xml.push_str(" applyBorder=\"1\"");
        }
        let has_align = cell.align.is_some() || cell.valign.is_some() || cell.wrap;
        let has_prot = cell.locked.is_some();
        if !has_align && !has_prot {
            xml.push_str("/>");
        } else {
            xml.push('>');
            if has_align {
                xml.push_str("<alignment");
                if let Some(h) = &cell.align {
                    xml.push_str(&format!(" horizontal=\"{h}\""));
                }
                if let Some(v) = &cell.valign {
                    let vv = match v.as_str() {
                        "top" => "top",
                        "center" => "center",
                        "bottom" => "bottom",
                        _ => v,
                    };
                    xml.push_str(&format!(" vertical=\"{vv}\""));
                }
                if cell.wrap {
                    xml.push_str(" wrapText=\"1\"");
                }
                xml.push_str("/>");
            }
            if let Some(locked) = cell.locked {
                xml.push_str(&format!(
                    "<protection locked=\"{}\" lockText=\"1\"/>",
                    if locked { "1" } else { "0" }
                ));
            }
            xml.push_str("</xf>");
        }
        let id = self.xfs.len();
        self.xfs.push((key.clone(), xml));
        self.xf_map.insert(key, id);
        id
    }

    fn add_dxf_fill(&mut self, argb: &str) -> usize {
        let xml = format!(
            "<dxf><fill><patternFill patternType=\"solid\"><fgColor rgb=\"{argb}\"/><bgColor indexed=\"64\"/></patternFill></fill></dxf>"
        );
        let id = self.dxfs.len();
        self.dxfs.push(xml);
        id
    }

    fn build(&self) -> String {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
        );
        if self.num_fmts.is_empty() {
            out.push_str("<numFmts count=\"0\"/>");
        } else {
            out.push_str(&format!("<numFmts count=\"{}\">", self.num_fmts.len()));
            for (code, id) in &self.num_fmts {
                out.push_str(&format!(
                    "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                    escape_xml(code)
                ));
            }
            out.push_str("</numFmts>");
        }
        out.push_str(&format!("<fonts count=\"{}\">", self.fonts.len()));
        for f in &self.fonts {
            out.push_str(f);
        }
        out.push_str("</fonts>");
        out.push_str(&format!("<fills count=\"{}\">", self.fills.len()));
        for f in &self.fills {
            out.push_str(f);
        }
        out.push_str("</fills>");
        out.push_str(&format!("<borders count=\"{}\">", self.borders.len()));
        for b in &self.borders {
            out.push_str(b);
        }
        out.push_str("</borders>");
        out.push_str("<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>");
        out.push_str(&format!("<cellXfs count=\"{}\">", self.xfs.len()));
        for (_, xml) in &self.xfs {
            out.push_str(xml);
        }
        out.push_str("</cellXfs>");
        out.push_str("<cellStyles count=\"2\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/><cellStyle name=\"Hyperlink\" xfId=\"0\" builtinId=\"8\"/></cellStyles>");
        if self.dxfs.is_empty() {
            out.push_str("<dxfs count=\"0\"/>");
        } else {
            out.push_str(&format!("<dxfs count=\"{}\">", self.dxfs.len()));
            for d in &self.dxfs {
                out.push_str(d);
            }
            out.push_str("</dxfs>");
        }
        out.push_str("<tableStyles count=\"0\" defaultTableStyle=\"TableStyleMedium9\" defaultPivotStyle=\"PivotStyleLight16\"/>");
        out.push_str("</styleSheet>");
        out
    }
}

// ── sheet model ───────────────────────────────────────────────────────────

struct Conditional {
    range: String,
    kind: String,
    operator: Option<String>,
    formula: Vec<String>,
    fill: Option<String>,
    start_color: Option<String>,
    end_color: Option<String>,
}

struct ChartSpec {
    kind: String,
    title: Option<String>,
    anchor: String,
    data: String,
    categories: Option<String>,
    titles_from_data: bool,
}

struct Validation {
    range: String,
    vtype: String,
    formula1: String,
    allow_blank: bool,
}

struct TableSpec {
    name: String,
    range: String,
    style: String,
    row_stripes: bool,
    column_stripes: bool,
}

struct SheetBuild {
    name: String,
    cells: BTreeMap<(u32, u32), Cell>,
    max_row: u32,
    max_col: u32,
    col_widths: BTreeMap<String, f64>,
    row_heights: BTreeMap<u32, f64>,
    merges: Vec<String>,
    freeze: Option<String>,
    autofilter: Option<String>,
    conditionals: Vec<Conditional>,
    charts: Vec<ChartSpec>,
    validations: Vec<Validation>,
    tables: Vec<TableSpec>,
    unlock: Vec<String>,
    password: Option<String>,
}

fn parse_sheet(spec: &Value) -> Result<SheetBuild, XlsxCreateError> {
    let obj = spec
        .as_object()
        .ok_or_else(|| XlsxCreateError::InvalidSpec("sheet must be an object".to_string()))?;
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Sheet1")
        .to_string();
    if name.is_empty() || name.len() > 31 {
        return Err(XlsxCreateError::InvalidSpec(
            "sheet name must be 1..31 chars".to_string(),
        ));
    }
    let mut cells: BTreeMap<(u32, u32), Cell> = BTreeMap::new();
    let mut max_row: u32 = 0;
    let mut max_col: u32 = 0;
    if let Some(rows) = obj.get("rows") {
        let arr = rows
            .as_array()
            .ok_or_else(|| XlsxCreateError::InvalidSpec("rows must be an array".to_string()))?;
        for (r_idx, row) in arr.iter().enumerate() {
            let row_arr = row.as_array().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("each row must be an array".to_string())
            })?;
            let r = (r_idx + 1) as u32;
            max_row = max_row.max(r);
            for (c_idx, item) in row_arr.iter().enumerate() {
                let c = (c_idx + 1) as u32;
                max_col = max_col.max(c);
                let cell = parse_cell(item)?;
                if !matches!(cell.value, CellValue::Empty)
                    || cell.number_format.is_some()
                    || cell.bold
                    || cell.italic
                    || cell.font_size.is_some()
                    || cell.font_color.is_some()
                    || cell.fill.is_some()
                    || cell.border.is_some()
                    || cell.align.is_some()
                    || cell.valign.is_some()
                    || cell.wrap
                    || cell.hyperlink.is_some()
                    || cell.note.is_some()
                {
                    cells.insert((r, c), cell);
                }
            }
        }
    }
    if let Some(extra) = obj.get("cells") {
        let map = extra
            .as_object()
            .ok_or_else(|| XlsxCreateError::InvalidSpec("cells must be an object".to_string()))?;
        for (coord, js) in map {
            let (c, r) = split_coord(coord)?;
            max_row = max_row.max(r);
            max_col = max_col.max(c);
            let cell = parse_cell(js)?;
            cells.insert((r, c), cell);
        }
    }
    let mut col_widths = BTreeMap::new();
    if let Some(w) = obj.get("column_widths") {
        let map = w.as_object().ok_or_else(|| {
            XlsxCreateError::InvalidSpec("column_widths must be an object".to_string())
        })?;
        for (k, v) in map {
            column_index_from_string(k)?;
            let n = v.as_f64().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("column width must be a number".to_string())
            })?;
            col_widths.insert(k.to_uppercase(), n);
        }
    }
    let mut row_heights = BTreeMap::new();
    if let Some(h) = obj.get("row_heights") {
        let map = h.as_object().ok_or_else(|| {
            XlsxCreateError::InvalidSpec("row_heights must be an object".to_string())
        })?;
        for (k, v) in map {
            let r: u32 = k
                .trim()
                .parse()
                .map_err(|_| XlsxCreateError::InvalidSpec(format!("bad row height key {k:?}")))?;
            let n = v.as_f64().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("row height must be a number".to_string())
            })?;
            row_heights.insert(r, n);
        }
    }
    let mut merges = Vec::new();
    if let Some(m) = obj.get("merges") {
        let arr = m
            .as_array()
            .ok_or_else(|| XlsxCreateError::InvalidSpec("merges must be an array".to_string()))?;
        for v in arr {
            let s = v.as_str().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("merge must be a string".to_string())
            })?;
            range_boundaries(s)?;
            merges.push(s.to_string());
        }
    }
    let freeze = obj
        .get("freeze_panes")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if let Some(f) = &freeze {
        split_coord(f)?;
    }
    let autofilter = obj
        .get("autofilter")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if let Some(a) = &autofilter {
        range_boundaries(a)?;
    }
    let mut conditionals = Vec::new();
    if let Some(list) = obj.get("conditional_formats") {
        let arr = list.as_array().ok_or_else(|| {
            XlsxCreateError::InvalidSpec("conditional_formats must be an array".to_string())
        })?;
        for item in arr {
            let o = item.as_object().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("conditional format must be an object".to_string())
            })?;
            let range = o.get("range").and_then(|v| v.as_str()).ok_or_else(|| {
                XlsxCreateError::InvalidSpec("conditional range required".to_string())
            })?;
            range_boundaries(range)?;
            let kind = o
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("cell_is")
                .to_string();
            if kind != "cell_is" && kind != "color_scale" {
                return Err(XlsxCreateError::InvalidSpec(format!(
                    "unknown conditional type {kind:?}"
                )));
            }
            let operator = o
                .get("operator")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let mut formula = Vec::new();
            if let Some(f) = o.get("formula") {
                let arr = f.as_array().ok_or_else(|| {
                    XlsxCreateError::InvalidSpec("conditional formula must be an array".to_string())
                })?;
                for v in arr {
                    formula.push(
                        v.as_str()
                            .ok_or_else(|| {
                                XlsxCreateError::InvalidSpec(
                                    "conditional formula entries must be strings".to_string(),
                                )
                            })?
                            .to_string(),
                    );
                }
            }
            let fill = o
                .get("fill")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if let Some(f) = &fill {
                normalize_argb(f)?;
            }
            let start_color = o
                .get("start_color")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let end_color = o
                .get("end_color")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if let Some(c) = &start_color {
                normalize_argb(c)?;
            }
            if let Some(c) = &end_color {
                normalize_argb(c)?;
            }
            conditionals.push(Conditional {
                range: range.to_string(),
                kind,
                operator,
                formula,
                fill,
                start_color,
                end_color,
            });
        }
    }
    let mut charts = Vec::new();
    if let Some(list) = obj.get("charts") {
        let arr = list
            .as_array()
            .ok_or_else(|| XlsxCreateError::InvalidSpec("charts must be an array".to_string()))?;
        for item in arr {
            let o = item.as_object().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("chart must be an object".to_string())
            })?;
            let kind = o
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("bar")
                .to_string();
            if kind != "bar" && kind != "line" && kind != "pie" {
                return Err(XlsxCreateError::InvalidSpec(format!(
                    "unknown chart type {kind:?}"
                )));
            }
            let data = o
                .get("data")
                .and_then(|v| v.as_str())
                .ok_or_else(|| XlsxCreateError::InvalidSpec("chart data required".to_string()))?;
            range_boundaries(data)?;
            let categories = o
                .get("categories")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if let Some(c) = &categories {
                range_boundaries(c)?;
            }
            let anchor = o
                .get("anchor")
                .and_then(|v| v.as_str())
                .unwrap_or("H2")
                .to_string();
            split_coord(&anchor)?;
            charts.push(ChartSpec {
                kind,
                title: o
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                anchor,
                data: data.to_string(),
                categories,
                titles_from_data: o
                    .get("titles_from_data")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
            });
        }
    }
    let mut validations = Vec::new();
    if let Some(list) = obj.get("validations") {
        let arr = list.as_array().ok_or_else(|| {
            XlsxCreateError::InvalidSpec("validations must be an array".to_string())
        })?;
        for item in arr {
            let o = item.as_object().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("validation must be an object".to_string())
            })?;
            let range = o.get("range").and_then(|v| v.as_str()).ok_or_else(|| {
                XlsxCreateError::InvalidSpec("validation range required".to_string())
            })?;
            range_boundaries(range)?;
            let formula1 = o.get("formula1").and_then(|v| v.as_str()).ok_or_else(|| {
                XlsxCreateError::InvalidSpec("validation formula1 required".to_string())
            })?;
            validations.push(Validation {
                range: range.to_string(),
                vtype: o
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("list")
                    .to_string(),
                formula1: formula1.to_string(),
                allow_blank: o
                    .get("allow_blank")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
            });
        }
    }
    let mut tables = Vec::new();
    if let Some(list) = obj.get("tables") {
        let arr = list
            .as_array()
            .ok_or_else(|| XlsxCreateError::InvalidSpec("tables must be an array".to_string()))?;
        for item in arr {
            let o = item.as_object().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("table must be an object".to_string())
            })?;
            let name = o
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| XlsxCreateError::InvalidSpec("table name required".to_string()))?;
            let range = o
                .get("range")
                .and_then(|v| v.as_str())
                .ok_or_else(|| XlsxCreateError::InvalidSpec("table range required".to_string()))?;
            range_boundaries(range)?;
            tables.push(TableSpec {
                name: name.to_string(),
                range: range.to_string(),
                style: o
                    .get("style")
                    .and_then(|v| v.as_str())
                    .unwrap_or("TableStyleMedium9")
                    .to_string(),
                row_stripes: o
                    .get("row_stripes")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                column_stripes: o
                    .get("column_stripes")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            });
        }
    }
    let mut unlock = Vec::new();
    let mut password = None;
    if let Some(p) = obj.get("protection") {
        let o = p.as_object().ok_or_else(|| {
            XlsxCreateError::InvalidSpec("protection must be an object".to_string())
        })?;
        if let Some(list) = o.get("unlock") {
            let arr = list.as_array().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("unlock must be an array".to_string())
            })?;
            for v in arr {
                let s = v.as_str().ok_or_else(|| {
                    XlsxCreateError::InvalidSpec("unlock range must be a string".to_string())
                })?;
                range_boundaries(s)?;
                unlock.push(s.to_string());
            }
        }
        if let Some(pw) = o.get("password") {
            password = Some(
                pw.as_str()
                    .ok_or_else(|| {
                        XlsxCreateError::InvalidSpec("password must be a string".to_string())
                    })?
                    .to_string(),
            );
        }
    }
    Ok(SheetBuild {
        name,
        cells,
        max_row,
        max_col,
        col_widths,
        row_heights,
        merges,
        freeze,
        autofilter,
        conditionals,
        charts,
        validations,
        tables,
        unlock,
        password,
    })
}

// ── cell xml ──────────────────────────────────────────────────────────────

fn cell_xml(r: u32, c: u32, cell: &Cell, style_id: usize) -> String {
    let coord = cell_coordinate(c, r);
    let s_attr = if style_id == 0 {
        String::new()
    } else {
        format!(" s=\"{style_id}\"")
    };
    match &cell.value {
        CellValue::Empty => {
            if style_id == 0 && cell.hyperlink.is_none() && cell.note.is_none() {
                String::new()
            } else {
                format!("<c r=\"{coord}\"{s_attr}/>")
            }
        }
        CellValue::Bool(b) => {
            let v = if *b { "1" } else { "0" };
            format!("<c r=\"{coord}\"{s_attr} t=\"b\"><v>{v}</v></c>")
        }
        CellValue::Number(n) => {
            let v = if n.fract() == 0.0 && n.is_finite() && n.abs() < 1e15 {
                format!("{}", *n as i64)
            } else {
                format!("{n}")
            };
            format!("<c r=\"{coord}\"{s_attr}><v>{v}</v></c>")
        }
        CellValue::Text(s) => {
            format!(
                "<c r=\"{coord}\"{s_attr} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                escape_xml(s)
            )
        }
        CellValue::Date(d) => {
            let v = excel_serial_date(*d);
            let text = if v.fract() == 0.0 {
                format!("{}", v as i64)
            } else {
                format!("{v}")
            };
            format!("<c r=\"{coord}\"{s_attr}><v>{text}</v></c>")
        }
        CellValue::DateTime(dt) => {
            let v = excel_serial_datetime(*dt);
            format!("<c r=\"{coord}\"{s_attr}><v>{v}</v></c>")
        }
        CellValue::Formula(f) => {
            let inner = escape_xml(formula_for_xml(f));
            format!("<c r=\"{coord}\"{s_attr}><f>{inner}</f></c>")
        }
    }
}

// ── workbook assembly ─────────────────────────────────────────────────────

struct BuiltSheet {
    name: String,
    sheet_xml: String,
    rels_xml: Option<String>,
    drawing_xml: Option<String>,
    drawing_rels_xml: Option<String>,
    chart_xmls: Vec<String>,
    table_xmls: Vec<String>,
    comments_xml: Option<String>,
    vml_xml: Option<String>,
}

fn split_data_ref(sheet: &str, data: &str, titles_from_data: bool) -> (Option<String>, String) {
    let (sc, sr, ec, er) = range_boundaries(data).expect("validated");
    if !titles_from_data {
        return (None, qualify_ref(sheet, data));
    }
    if sr == er && sc == ec {
        return (None, qualify_ref(sheet, data));
    }
    if er > sr {
        let title = format!("{}!{}", quote_sheet(sheet), cell_coordinate(sc, sr));
        let rest = format!(
            "{}!{}:{}",
            quote_sheet(sheet),
            cell_coordinate(sc, sr + 1),
            cell_coordinate(ec, er)
        );
        (Some(title), rest)
    } else {
        let title = format!("{}!{}", quote_sheet(sheet), cell_coordinate(sc, sr));
        let rest = format!(
            "{}!{}:{}",
            quote_sheet(sheet),
            cell_coordinate(sc + 1, sr),
            cell_coordinate(ec, er)
        );
        (Some(title), rest)
    }
}

fn chart_xml(
    kind: &str,
    title: &Option<String>,
    sheet: &str,
    data: &str,
    cats: &Option<String>,
    titles: bool,
) -> String {
    let (tx_ref, val_ref) = split_data_ref(sheet, data, titles);
    let cat_ref = cats.as_ref().map(|c| qualify_ref(sheet, c));
    let title_xml = match title {
        Some(t) => format!(
            "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr/></a:pPr><a:r><a:rPr/><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:layout/></c:title>",
            escape_xml(t)
        ),
        None => "<c:title><c:tx><c:rich/></c:tx></c:title>".to_string(),
    };
    // When upstream leaves the title empty it still writes one; keep the
    // element only when a title exists to stay readable.
    let title_part = if title.is_some() {
        title_xml
    } else {
        String::new()
    };
    let tx_xml = match tx_ref {
        Some(r) => format!(
            "<c:tx><c:strRef><c:f>{}</c:f></c:strRef></c:tx>",
            escape_xml(&r)
        ),
        None => String::new(),
    };
    let cat_xml = match cat_ref {
        Some(r) => format!(
            "<c:cat><c:strRef><c:f>{}</c:f></c:strRef></c:cat>",
            escape_xml(&r)
        ),
        None => String::new(),
    };
    let val_xml = format!(
        "<c:val><c:numRef><c:f>{}</c:f></c:numRef></c:val>",
        escape_xml(&val_ref)
    );
    let ser =
        format!("<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>{tx_xml}{cat_xml}{val_xml}</c:ser>");
    let plot = match kind {
        "bar" => format!(
            "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{ser}<c:axId val=\"10\"/><c:axId val=\"100\"/></c:barChart><c:catAx><c:axId val=\"10\"/><c:axPos val=\"b\"/></c:catAx><c:valAx><c:axId val=\"100\"/><c:axPos val=\"l\"/></c:valAx>"
        ),
        "line" => format!(
            "<c:lineChart><c:grouping val=\"standard\"/>{ser}<c:axId val=\"10\"/><c:axId val=\"100\"/></c:lineChart><c:catAx><c:axId val=\"10\"/><c:axPos val=\"b\"/></c:catAx><c:valAx><c:axId val=\"100\"/><c:axPos val=\"l\"/></c:valAx>"
        ),
        _ => format!("<c:pieChart>{ser}</c:pieChart>"),
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><c:chart><c:autoTitleDeleted val=\"0\"/>{title_part}<c:plotArea><c:layout/>{plot}</c:plotArea><c:legend><c:legendPos val=\"r\"/><c:layout/></c:legend></c:chart></c:chartSpace>"
    )
}

fn drawing_xml(anchors: &[(String, usize)]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">",
    );
    for (anchor, chart_idx) in anchors {
        let (ac, ar) = split_coord(anchor).expect("validated anchor");
        let (col, row) = (ac - 1, ar - 1);
        let rid = format!("rId{}", chart_idx + 1);
        out.push_str(&format!(
            "<xdr:twoCellAnchor><xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame macro=\"\"><xdr:nvGraphicFrame><xdr:cNvPr id=\"{}\" name=\"Chart {}\"/></xdr:nvGraphicFrame><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"{rid}\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>",
            col + 8,
            row + 15,
            chart_idx + 2,
            chart_idx + 1
        ));
    }
    out.push_str("</xdr:wsDr>");
    out
}

fn table_xml(id: u32, spec: &TableSpec, headers: &[String]) -> String {
    let (sc, _sr, ec, _er) = range_boundaries(&spec.range).expect("validated");
    let count = (ec - sc + 1) as usize;
    let mut cols = String::new();
    for i in 0..count {
        let name = headers
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("Column{}", i + 1));
        cols.push_str(&format!(
            "<tableColumn id=\"{}\" name=\"{}\"/>",
            i + 1,
            escape_xml(&name)
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><table xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" id=\"{id}\" name=\"{name}\" displayName=\"{name}\" ref=\"{range}\" headerRowCount=\"1\"><autoFilter ref=\"{range}\"/><tableColumns count=\"{count}\">{cols}</tableColumns><tableStyleInfo name=\"{style}\" showFirstColumn=\"0\" showLastColumn=\"0\" showRowStripes=\"{rs}\" showColumnStripes=\"{cs}\"/></table>",
        name = escape_xml(&spec.name),
        range = escape_xml(&spec.range),
        style = escape_xml(&spec.style),
        rs = if spec.row_stripes { "1" } else { "0" },
        cs = if spec.column_stripes { "1" } else { "0" },
    )
}

fn comments_xml(authors: &[String], comments: &[(String, Note)]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><authors>",
    );
    for a in authors {
        out.push_str(&format!("<author>{}</author>", escape_xml(a)));
    }
    out.push_str("</authors><commentList>");
    let mut id_of: HashMap<&str, usize> = HashMap::new();
    for (i, a) in authors.iter().enumerate() {
        id_of.insert(a.as_str(), i);
    }
    for (coord, note) in comments {
        let id = id_of.get(note.author.as_str()).copied().unwrap_or(0);
        out.push_str(&format!(
            "<comment ref=\"{coord}\" authorId=\"{id}\"><text><r><t xml:space=\"preserve\">{}</t></r></text></comment>",
            escape_xml(&note.text)
        ));
    }
    out.push_str("</commentList></comments>");
    out
}

fn vml_xml(comments: &[(String, Note)]) -> String {
    let mut out = String::from(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"1\"/></o:shapelayout><v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\" path=\"m,l,21600r21600,l21600,xe\"><v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype>",
    );
    for (i, (coord, _)) in comments.iter().enumerate() {
        let (c, r) = split_coord(coord).expect("validated comment coord");
        out.push_str(&format!(
            "<v:shape id=\"_x0000_s{}\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:59.25pt;margin-top:1.5pt;width:96pt;height:55.5pt;z-index:{}\" fillcolor=\"#ffffe1\" strokecolor=\"#000000\" o:insetmode=\"auto\"><v:fill color2=\"#ffffe1\"/><v:shadow on=\"t\" color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/><v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"/></v:textbox><x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/><x:Row>{}</x:Row><x:Column>{}</x:Column></x:ClientData></v:shape>",
            1025 + i,
            i + 1,
            r - 1,
            c - 1
        ));
    }
    out.push_str("</xml>");
    out
}

/// Build the `.xlsx` bytes plus sheet names from a parsed JSON spec.
pub fn create_xlsx_bytes(spec: &Value) -> Result<(Vec<u8>, Vec<String>), XlsxCreateError> {
    let obj = spec
        .as_object()
        .ok_or_else(|| XlsxCreateError::InvalidSpec("spec must be an object".to_string()))?;
    let mut sheets: Vec<SheetBuild> = Vec::new();
    if let Some(list) = obj.get("sheets") {
        let arr = list
            .as_array()
            .ok_or_else(|| XlsxCreateError::InvalidSpec("sheets must be an array".to_string()))?;
        for s in arr {
            sheets.push(parse_sheet(s)?);
        }
    }
    let mut defined: Vec<(String, String)> = Vec::new();
    if let Some(d) = obj.get("defined_names") {
        let map = d.as_object().ok_or_else(|| {
            XlsxCreateError::InvalidSpec("defined_names must be an object".to_string())
        })?;
        for (k, v) in map {
            let r = v.as_str().ok_or_else(|| {
                XlsxCreateError::InvalidSpec("defined name value must be a string".to_string())
            })?;
            defined.push((k.clone(), r.to_string()));
        }
    }
    let full_calc = obj
        .get("full_calc_on_load")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Apply protection unlocks before styling so unlocked cells get xf locked=0.
    for sheet in sheets.iter_mut() {
        if sheet.unlock.is_empty() && sheet.password.is_none() {
            continue;
        }
        for idx in 0..sheet.unlock.len() {
            let rng = sheet.unlock[idx].clone();
            let (sc, sr, ec, er) = range_boundaries(&rng)?;
            for r in sr..=er {
                for c in sc..=ec {
                    let entry = sheet.cells.entry((r, c)).or_default();
                    entry.locked = Some(false);
                }
            }
        }
    }

    let mut styles = StylesBuilder::new();
    // Register conditional fills first so dxf ids are stable.
    let mut cond_dxf: Vec<Vec<Option<usize>>> = Vec::new();
    for sheet in &sheets {
        let mut row_ids = Vec::new();
        for cond in &sheet.conditionals {
            if cond.kind == "cell_is" {
                let fill = cond.fill.as_deref().unwrap_or("FFC7CE");
                let argb = normalize_argb(fill)?;
                row_ids.push(Some(styles.add_dxf_fill(&argb)));
            } else {
                row_ids.push(None);
            }
        }
        cond_dxf.push(row_ids);
    }
    // Register every cell style.
    let mut style_ids: Vec<BTreeMap<(u32, u32), usize>> = Vec::new();
    for sheet in &sheets {
        let mut map = BTreeMap::new();
        for ((r, c), cell) in &sheet.cells {
            map.insert((*r, *c), styles.xf_id(cell));
        }
        style_ids.push(map);
    }

    let mut built: Vec<BuiltSheet> = Vec::new();
    let mut table_counter: u32 = 0;
    for (s_idx, sheet) in sheets.iter().enumerate() {
        let smap = &style_ids[s_idx];
        // dimension
        let dim = if sheet.max_row == 0 || sheet.max_col == 0 {
            "A1".to_string()
        } else {
            format!("A1:{}", cell_coordinate(sheet.max_col, sheet.max_row))
        };
        let mut xml = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">",
        );
        xml.push_str(&format!("<dimension ref=\"{dim}\"/>"));
        // sheetViews / freeze
        if let Some(f) = &sheet.freeze {
            let (fc, fr) = split_coord(f)?;
            let xs = if fc > 1 { fc - 1 } else { 0 };
            let ys = if fr > 1 { fr - 1 } else { 0 };
            let pane = if xs > 0 && ys > 0 {
                "bottomRight"
            } else if xs > 0 {
                "topRight"
            } else {
                "bottomLeft"
            };
            xml.push_str(&format!(
                "<sheetViews><sheetView workbookViewId=\"0\"><pane xSplit=\"{xs}\" ySplit=\"{ys}\" topLeftCell=\"{f}\" activePane=\"{pane}\" state=\"frozen\"/><selection pane=\"{pane}\" activeCell=\"{f}\" sqref=\"{f}\"/></sheetView></sheetViews>"
            ));
        } else {
            xml.push_str("<sheetViews><sheetView workbookViewId=\"0\"/></sheetViews>");
        }
        xml.push_str("<sheetFormat defaultRowHeight=\"15\"/>");
        if !sheet.col_widths.is_empty() {
            xml.push_str("<cols>");
            let mut cols: Vec<(u32, f64)> = sheet
                .col_widths
                .iter()
                .map(|(k, v)| (column_index_from_string(k).expect("validated"), *v))
                .collect();
            cols.sort_by_key(|(idx, _)| *idx);
            for (idx, w) in cols {
                xml.push_str(&format!(
                    "<col min=\"{idx}\" max=\"{idx}\" width=\"{w}\" customWidth=\"1\"/>"
                ));
            }
            xml.push_str("</cols>");
        }
        // sheetData
        xml.push_str("<sheetData>");
        let mut rows: BTreeMap<u32, Vec<(u32, &Cell)>> = BTreeMap::new();
        for ((r, c), cell) in &sheet.cells {
            rows.entry(*r).or_default().push((*c, cell));
        }
        let top = if sheet.max_row == 0 { 0 } else { sheet.max_row };
        for r in 1..=top {
            let h = sheet.row_heights.get(&r);
            if let Some(cells) = rows.get(&r) {
                let mut sorted = cells.clone();
                sorted.sort_by_key(|(c, _)| *c);
                match h {
                    Some(ht) => {
                        xml.push_str(&format!("<row r=\"{r}\" ht=\"{ht}\" customHeight=\"1\">"))
                    }
                    None => xml.push_str(&format!("<row r=\"{r}\">")),
                }
                for (c, cell) in sorted {
                    let sid = smap.get(&(r, c)).copied().unwrap_or(0);
                    xml.push_str(&cell_xml(r, c, cell, sid));
                }
                xml.push_str("</row>");
            } else if h.is_some() {
                let ht = h.expect("present");
                xml.push_str(&format!("<row r=\"{r}\" ht=\"{ht}\" customHeight=\"1\"/>"));
            }
        }
        xml.push_str("</sheetData>");
        if !sheet.merges.is_empty() {
            xml.push_str(&format!("<mergeCells count=\"{}\">", sheet.merges.len()));
            for m in &sheet.merges {
                xml.push_str(&format!("<mergeCell ref=\"{m}\"/>"));
            }
            xml.push_str("</mergeCells>");
        }
        // conditional formatting
        for (i, cond) in sheet.conditionals.iter().enumerate() {
            let dxf = cond_dxf[s_idx][i];
            xml.push_str(&format!(
                "<conditionalFormatting sqref=\"{}\">",
                escape_xml(&cond.range)
            ));
            if cond.kind == "color_scale" {
                let sc = cond.start_color.as_deref().unwrap_or("FFF8696B");
                let ec = cond.end_color.as_deref().unwrap_or("FF63BE7B");
                let scn = normalize_argb(sc)?;
                let ecn = normalize_argb(ec)?;
                xml.push_str(&format!(
                    "<cfRule type=\"colorScale\" priority=\"{}\"><colorScale><cfvo type=\"min\"/><cfvo type=\"max\"/><color rgb=\"{scn}\"/><color rgb=\"{ecn}\"/></colorScale></cfRule>",
                    i + 1
                ));
            } else {
                let op = cond.operator.as_deref().unwrap_or("greaterThan");
                let dxf_id = dxf.unwrap_or(0);
                xml.push_str(&format!(
                    "<cfRule type=\"cellIs\" dxfId=\"{dxf_id}\" priority=\"{}\" operator=\"{}\">",
                    i + 1,
                    escape_xml(op)
                ));
                let formulas = if cond.formula.is_empty() {
                    vec!["0".to_string()]
                } else {
                    cond.formula.clone()
                };
                for f in formulas {
                    xml.push_str(&format!("<formula>{}</formula>", escape_xml(&f)));
                }
                xml.push_str("</cfRule>");
            }
            xml.push_str("</conditionalFormatting>");
        }
        if let Some(a) = &sheet.autofilter {
            xml.push_str(&format!("<autoFilter ref=\"{}\"/>", escape_xml(a)));
        }
        if !sheet.validations.is_empty() {
            xml.push_str(&format!(
                "<dataValidations count=\"{}\">",
                sheet.validations.len()
            ));
            for v in &sheet.validations {
                xml.push_str(&format!(
                    "<dataValidation type=\"{}\" allowBlank=\"{}\" showDropDown=\"1\" sqref=\"{}\"><formula1>{}</formula1></dataValidation>",
                    escape_xml(&v.vtype),
                    if v.allow_blank { "1" } else { "0" },
                    escape_xml(&v.range),
                    escape_xml(&v.formula1)
                ));
            }
            xml.push_str("</dataValidations>");
        }
        // hyperlinks
        let mut hypers: Vec<(String, String)> = Vec::new();
        for ((r, c), cell) in &sheet.cells {
            if let Some(url) = &cell.hyperlink {
                hypers.push((cell_coordinate(*c, *r), url.clone()));
            }
        }
        hypers.sort();
        if !hypers.is_empty() {
            xml.push_str("<hyperlinks>");
            for (i, (coord, _)) in hypers.iter().enumerate() {
                xml.push_str(&format!(
                    "<hyperlink ref=\"{coord}\" r:id=\"rIdHyp{}\"/>",
                    i + 1
                ));
            }
            xml.push_str("</hyperlinks>");
        }
        // comments authors
        let mut comments: Vec<(String, Note)> = Vec::new();
        for ((r, c), cell) in &sheet.cells {
            if let Some(n) = &cell.note {
                comments.push((cell_coordinate(*c, *r), n.clone()));
            }
        }
        comments.sort_by(|a, b| a.0.cmp(&b.0));
        // table parts
        if !sheet.tables.is_empty() {
            xml.push_str(&format!("<tableParts count=\"{}\">", sheet.tables.len()));
            for (i, _) in sheet.tables.iter().enumerate() {
                xml.push_str(&format!("<tablePart r:id=\"rIdTab{}\"/>", i + 1));
            }
            xml.push_str("</tableParts>");
        }
        // protection
        if sheet.password.is_some() || !sheet.unlock.is_empty() {
            match &sheet.password {
                Some(pw) => {
                    let h = hash_sheet_password(pw);
                    xml.push_str(&format!("<sheetProtection password=\"{h}\" sheet=\"1\"/>"));
                }
                None => xml.push_str("<sheetProtection sheet=\"1\"/>"),
            }
        }
        // drawing / comments / legacyDrawing refs
        let has_drawing = !sheet.charts.is_empty();
        let has_comments = !comments.is_empty();
        if has_drawing {
            xml.push_str("<drawing r:id=\"rIdDraw\"/>");
        }
        if has_comments {
            xml.push_str("<legacyDrawing r:id=\"rIdVml\"/>");
        }
        xml.push_str("</worksheet>");

        // auxiliary parts
        let mut chart_xmls = Vec::new();
        let mut drawing_xml_opt = None;
        let mut drawing_rels_opt = None;
        if has_drawing {
            let mut anchors = Vec::new();
            for (i, ch) in sheet.charts.iter().enumerate() {
                chart_xmls.push(chart_xml(
                    &ch.kind,
                    &ch.title,
                    &sheet.name,
                    &ch.data,
                    &ch.categories,
                    ch.titles_from_data,
                ));
                anchors.push((ch.anchor.clone(), i));
            }
            drawing_xml_opt = Some(drawing_xml(&anchors));
            let mut rels = String::from(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            );
            for i in 0..chart_xmls.len() {
                rels.push_str(&format!(
                    "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart\" Target=\"../charts/chart{}.xml\"/>",
                    i + 1,
                    s_idx * 100 + i + 1
                ));
            }
            rels.push_str("</Relationships>");
            drawing_rels_opt = Some(rels);
        }
        let mut table_xmls = Vec::new();
        for t in &sheet.tables {
            table_counter += 1;
            // headers from first row of the table range when present.
            let (sc, sr, ec, _) = range_boundaries(&t.range)?;
            let mut headers = Vec::new();
            for c in sc..=ec {
                let h = sheet
                    .cells
                    .get(&(sr, c))
                    .map(|cell| match &cell.value {
                        CellValue::Text(s) => s.clone(),
                        CellValue::Number(n) => {
                            if n.fract() == 0.0 {
                                format!("{}", *n as i64)
                            } else {
                                format!("{n}")
                            }
                        }
                        CellValue::Bool(b) => {
                            if *b {
                                "TRUE".to_string()
                            } else {
                                "FALSE".to_string()
                            }
                        }
                        CellValue::Formula(f) => f.clone(),
                        CellValue::Date(d) => d.to_string(),
                        CellValue::DateTime(dt) => dt.to_string(),
                        CellValue::Empty => String::new(),
                    })
                    .unwrap_or_default();
                headers.push(if h.is_empty() {
                    format!("Column{}", headers.len() + 1)
                } else {
                    h
                });
            }
            table_xmls.push(table_xml(table_counter, t, &headers));
        }
        let mut comments_xml_opt = None;
        let mut vml_opt = None;
        if has_comments {
            let mut authors: Vec<String> = comments.iter().map(|(_, n)| n.author.clone()).collect();
            authors.sort();
            authors.dedup();
            comments_xml_opt = Some(comments_xml(&authors, &comments));
            vml_opt = Some(vml_xml(&comments));
        }
        // sheet rels
        let mut rels_parts: Vec<String> = Vec::new();
        let first_table_id = table_counter - sheet.tables.len() as u32 + 1;
        for (i, _) in sheet.tables.iter().enumerate() {
            let tid = first_table_id + i as u32;
            rels_parts.push(format!(
                "<Relationship Id=\"rIdTab{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/table\" Target=\"../tables/table{tid}.xml\"/>",
                i + 1
            ));
        }
        if has_drawing {
            rels_parts.push("<Relationship Id=\"rIdDraw\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing\" Target=\"../drawings/drawingDW.xml\"/>".replace("DW", &format!("{}", s_idx + 1)));
        }
        if has_comments {
            rels_parts.push(format!(
                "<Relationship Id=\"rIdCom\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"../comments{}.xml\"/>",
                s_idx + 1
            ));
            rels_parts.push(format!(
                "<Relationship Id=\"rIdVml\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing\" Target=\"../drawings/vmlDrawing{}.vml\"/>",
                s_idx + 1
            ));
        }
        // Hyperlink rels use distinct ids to avoid colliding with table ids.
        let mut hyp_start = 100u32;
        for (_, url) in hypers.iter() {
            rels_parts.push(format!(
                "<Relationship Id=\"rIdHyp{hyp_start}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
                escape_xml(url)
            ));
            hyp_start += 1;
        }
        // Fix hyperlink rIds in sheet xml to match rels (rIdHyp100...).
        if !hypers.is_empty() {
            for (i, _) in hypers.iter().enumerate() {
                let old = format!("rIdHyp{}", i + 1);
                let new = format!("rIdHyp{}", 100 + i);
                xml = xml.replacen(&old, &new, 1);
            }
        }
        let rels_xml = if rels_parts.is_empty() {
            None
        } else {
            Some(format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>",
                rels_parts.join("")
            ))
        };
        built.push(BuiltSheet {
            name: sheet.name.clone(),
            sheet_xml: xml,
            rels_xml,
            drawing_xml: drawing_xml_opt,
            drawing_rels_xml: drawing_rels_opt,
            chart_xmls,
            table_xmls,
            comments_xml: comments_xml_opt,
            vml_xml: vml_opt,
        });
    }

    let sheet_names: Vec<String> = built.iter().map(|b| b.name.clone()).collect();
    let styles_xml = styles.build();

    // workbook.xml
    let mut wb = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>",
    );
    for (i, b) in built.iter().enumerate() {
        wb.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>",
            escape_xml(&b.name),
            i + 1,
            i + 1
        ));
    }
    wb.push_str("</sheets>");
    if !defined.is_empty() {
        wb.push_str("<definedNames>");
        for (n, r) in &defined {
            wb.push_str(&format!(
                "<definedName name=\"{}\">{}</definedName>",
                escape_xml(n),
                escape_xml(r)
            ));
        }
        wb.push_str("</definedNames>");
    }
    if full_calc {
        wb.push_str("<calcPr fullCalcOnLoad=\"1\"/>");
    } else {
        wb.push_str("<calcPr/>");
    }
    wb.push_str("</workbook>");

    // workbook rels
    let mut wrels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for i in 0..built.len() {
        wrels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{}.xml\"/>",
            i + 1,
            i + 1
        ));
    }
    wrels.push_str(&format!(
        "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
        built.len() + 1
    ));
    wrels.push_str("</Relationships>");

    // content types (deterministic: charts numbered si*100+i+1 to match writer)
    let mut ct = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>",
    );
    for i in 0..built.len() {
        ct.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>",
            i + 1
        ));
    }
    let mut tid = 0u32;
    for b in &built {
        for _ in &b.table_xmls {
            tid += 1;
            ct.push_str(&format!(
                "<Override PartName=\"/xl/tables/table{tid}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml\"/>"
            ));
        }
    }
    for (si, b) in built.iter().enumerate() {
        if !b.chart_xmls.is_empty() {
            ct.push_str(&format!(
                "<Override PartName=\"/xl/drawings/drawing{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawing+xml\"/>",
                si + 1
            ));
            for (i, _) in b.chart_xmls.iter().enumerate() {
                ct.push_str(&format!(
                    "<Override PartName=\"/xl/charts/chart{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>",
                    si * 100 + i + 1
                ));
            }
        }
        if b.comments_xml.is_some() {
            ct.push_str(&format!(
                "<Override PartName=\"/xl/comments{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml\"/>",
                si + 1
            ));
            ct.push_str(&format!(
                "<Override PartName=\"/xl/drawings/vmlDrawing{}.vml\" ContentType=\"application/vnd.openxmlformats-officedocument.vmlDrawing\"/>",
                si + 1
            ));
        }
    }
    ct.push_str("</Types>");

    let core = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:creator>xlsx-skill</dc:creator><cp:lastModifiedBy>xlsx-skill</cp:lastModifiedBy></cp:coreProperties>";
    let app = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>xlsx-skill</Application></Properties>";
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/><Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/></Relationships>";

    let cursor = Cursor::new(Vec::new());
    let mut zf = zip::ZipWriter::new(cursor);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    {
        let mut add = |name: &str, data: &[u8]| -> Result<(), XlsxCreateError> {
            zf.start_file(name, opts)?;
            zf.write_all(data)?;
            Ok(())
        };
        add("[Content_Types].xml", ct.as_bytes())?;
        add("_rels/.rels", root_rels.as_bytes())?;
        add("docProps/core.xml", core.as_bytes())?;
        add("docProps/app.xml", app.as_bytes())?;
        add("xl/workbook.xml", wb.as_bytes())?;
        add("xl/_rels/workbook.xml.rels", wrels.as_bytes())?;
        add("xl/styles.xml", styles_xml.as_bytes())?;
        let mut global_table: u32 = 0;
        for (si, b) in built.iter().enumerate() {
            add(
                &format!("xl/worksheets/sheet{}.xml", si + 1),
                b.sheet_xml.as_bytes(),
            )?;
            if let Some(r) = &b.rels_xml {
                add(
                    &format!("xl/worksheets/_rels/sheet{}.xml.rels", si + 1),
                    r.as_bytes(),
                )?;
            }
            for txml in &b.table_xmls {
                global_table += 1;
                add(
                    &format!("xl/tables/table{global_table}.xml"),
                    txml.as_bytes(),
                )?;
            }
            if let Some(d) = &b.drawing_xml {
                add(&format!("xl/drawings/drawing{}.xml", si + 1), d.as_bytes())?;
            }
            if let Some(dr) = &b.drawing_rels_xml {
                add(
                    &format!("xl/drawings/_rels/drawing{}.xml.rels", si + 1),
                    dr.as_bytes(),
                )?;
            }
            for (i, cxml) in b.chart_xmls.iter().enumerate() {
                add(
                    &format!("xl/charts/chart{}.xml", si * 100 + i + 1),
                    cxml.as_bytes(),
                )?;
            }
            if let Some(c) = &b.comments_xml {
                add(&format!("xl/comments{}.xml", si + 1), c.as_bytes())?;
            }
            if let Some(v) = &b.vml_xml {
                add(
                    &format!("xl/drawings/vmlDrawing{}.vml", si + 1),
                    v.as_bytes(),
                )?;
            }
        }
    }
    let cursor = zf.finish()?;
    Ok((cursor.into_inner(), sheet_names))
}

/// Write a workbook from a JSON spec string to `output`, returning the
/// summary triple upstream prints: `ok`, `output`, `sheets`.
pub fn create_xlsx_from_spec_json(
    spec_json: &str,
    output: &Path,
) -> Result<Vec<String>, XlsxCreateError> {
    let spec: Value = serde_json::from_str(spec_json)?;
    let (bytes, sheets) = create_xlsx_bytes(&spec)?;
    std::fs::write(output, bytes)?;
    Ok(sheets)
}

/// Upstream stdout summary: `{"ok": true, "output": ..., "sheets": [...]}`.
pub fn summary_json(output: &str, sheets: &[String]) -> String {
    serde_json::json!({"ok": true, "output": output, "sheets": sheets}).to_string()
}
