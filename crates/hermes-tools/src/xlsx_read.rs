//! Read/inspect `.xlsx` workbooks: sheet inventory, JSON/CSV dumps, formula
//! listing, cell notes, and defined names.
//!
//! PARITY: skills/productivity/microsoft-office/scripts/xlsx_read.py @ a6d60ed
//! (160 LOC, ported 1:1).
//!
//! Behavior (upstream `main` argument mapping):
//! - `--sheets` → [`sheets_info`]: per-sheet name, dimensions, row/col counts,
//!   merged ranges, chart count, freeze panes, autofilter ref, tables, and
//!   protection flag, plus the workbook defined-names map.
//! - `--json [--sheet NAME] [--data-only]` → [`sheet_rows_json`]: the sheet's
//!   rows as a JSON array of arrays. The default sheet is the workbook's
//!   active sheet. `--data-only` returns cached formula results; otherwise a
//!   formula cell reads as its `"=FORMULA"` string.
//! - `--csv [--sheet NAME] [--data-only] [--out PATH] [--encoding ENC]` →
//!   [`sheet_rows_csv`] / [`write_sheet_csv`]. `None` renders as `""`.
//! - `--formulas [--sheet NAME]` → [`formulas`]: every formula cell with its
//!   cached value.
//! - `--notes [--sheet NAME]` → [`notes`]: legacy cell comments with author.
//! - `--names` → [`defined_names`].
//!
//! `--data-only` caveat (kept from the upstream docstring): cached formula
//! results exist only if the file was last saved by Excel/LibreOffice; the
//! port never computes formulas.
//!
//! PORT SEAMS (documented divergences):
//! - The workbook is read with `zip` + `roxmltree` (already crate
//!   dependencies, same as `read_extract`); `openpyxl` lazy behaviors that
//!   have no observable difference (e.g. loading the file twice for
//!   `--formulas`) are folded into a single parse.
//! - Date/datetime/time cells: upstream `openpyxl` converts date-formatted
//!   numerics to `datetime` objects (then `isoformat`). The port resolves the
//!   same signal from `xl/styles.xml` (built-in date `numFmtId`s plus custom
//!   format-code sniffing) and renders ISO strings directly. The 1900 leap
//!   bug is absorbed with the `1899-12-30` epoch, matching `openpyxl`.
//! - Shared formulas (`<f t="shared">` without inline text) report their
//!   cached value even with `data_only == false`; only inline `<f>` text is
//!   surfaced as `"=FORMULA"` (openpyxl expands shared templates).
//! - Modern threaded comments are not read; `cell.comment` upstream covers
//!   legacy comments, which is what [`notes`] parses.
//! - `charts` counts chart parts referenced by the sheet's rels (what
//!   `openpyxl` loads into `ws._charts` for a normally-saved file).
//! - CSV uses the `csv.writer` defaults (`,` delimiter, `QUOTE_MINIMAL`,
//!   `\r\n` terminator); floats render like Python `repr` (exponents carry an
//!   explicit sign, e.g. `1e+300`).
//! - `--out --encoding` supports the UTF-8 family (`utf-8`, `utf-8-sig`,
//!   `ascii`); anything else errors instead of using a Python codec.
//! - JSON key order/whitespace may differ from `json.dumps`; the parsed values
//!   match.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use chrono::NaiveDate;
use serde_json::{Map, Value};

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// Built-in number-format IDs Excel treats as dates (upstream `openpyxl`
/// resolves the same set through the style table).
const BUILTIN_DATE_FMT_IDS: [u32; 24] = [
    14, 15, 16, 17, 18, 19, 20, 21, 22, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 45, 46, 47, 50, 57,
];

/// Failure to read or parse the workbook. Callers surface `0` as
/// `{"ok": false, "error": msg}` (upstream `main` except arm).
#[derive(Debug)]
pub struct XlsxError(pub String);

impl std::fmt::Display for XlsxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for XlsxError {}

fn is_elem(n: roxmltree::Node, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(ns) && n.tag_name().name() == name
}

/// POSIX path normalization for zip part names (same rule as `read_extract`).
fn posix_normpath(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    parts.join("/")
}

/// 0-based column of a cell ref: `A1` → 0, `AB7` → 27.
fn col_index(ref_: &str) -> usize {
    let mut idx = 0usize;
    for ch in ref_.chars() {
        if !ch.is_ascii_alphabetic() {
            break;
        }
        idx = idx * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize) + 1;
    }
    idx.saturating_sub(1)
}

/// 1-based column number → letters: 1 → `A`, 28 → `AB`.
fn col_letters(mut col: u32) -> String {
    let mut out = Vec::new();
    while col > 0 {
        col -= 1;
        out.push((b'A' + (col % 26) as u8) as char);
        col /= 26;
    }
    out.iter().rev().collect()
}

/// Split a cell ref like `AB12` into 1-based `(col, row)`.
fn split_coord(ref_: &str) -> Option<(u32, u32)> {
    let cut = ref_.find(|c: char| !c.is_ascii_alphabetic())?;
    let col = col_index(ref_) as u32 + 1;
    let row: u32 = ref_[cut..].parse().ok()?;
    if col == 0 || row == 0 {
        return None;
    }
    Some((col, row))
}

fn coord(col: u32, row: u32) -> String {
    format!("{}{}", col_letters(col), row)
}

struct SheetMeta {
    name: String,
    rid: String,
}

struct Loaded {
    parts: HashMap<String, Vec<u8>>,
    sheets: Vec<SheetMeta>,
    active: usize,
    defined_names: Vec<(String, String)>,
    date1904: bool,
    shared: Vec<String>,
    xf_is_date: Vec<bool>,
}

fn read_zip(path: &str) -> Result<HashMap<String, Vec<u8>>, XlsxError> {
    let file = std::fs::File::open(path).map_err(|e| XlsxError(e.to_string()))?;
    let mut zf = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| XlsxError(format!("Not a valid XLSX: {e}")))?;
    let mut map = HashMap::new();
    for i in 0..zf.len() {
        let mut entry = zf
            .by_index(i)
            .map_err(|e| XlsxError(format!("Not a valid XLSX: {e}")))?;
        let name = entry.name().to_string();
        if name.ends_with('/') {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|e| XlsxError(format!("Not a valid XLSX: {e}")))?;
        map.insert(name, bytes);
    }
    Ok(map)
}

fn part_text(parts: &HashMap<String, Vec<u8>>, part: &str) -> Result<String, XlsxError> {
    let bytes = parts
        .get(part)
        .ok_or_else(|| XlsxError(format!("Missing {part}")))?;
    String::from_utf8(bytes.clone())
        .map_err(|e| XlsxError(format!("Malformed XML in {part}: {e}")))
}

fn part_text_optional(parts: &HashMap<String, Vec<u8>>, part: &str) -> Option<String> {
    parts.get(part).and_then(|b| String::from_utf8(b.clone()).ok())
}

fn parse_xml<'a>(text: &'a str, part: &str) -> Result<roxmltree::Document<'a>, XlsxError> {
    roxmltree::Document::parse(text)
        .map_err(|e| XlsxError(format!("Malformed XML in {part}: {e}")))
}

/// `Id` → `Target` map of a `.rels` part.
fn parse_rels(text: &str, part: &str) -> Result<HashMap<String, String>, XlsxError> {
    let doc = parse_xml(text, part)?;
    let mut out = HashMap::new();
    for rel in doc
        .descendants()
        .filter(|n| is_elem(*n, NS_PKG_REL, "Relationship"))
    {
        if let Some(id) = rel.attribute("Id") {
            out.insert(
                id.to_string(),
                rel.attribute("Target").unwrap_or("").to_string(),
            );
        }
    }
    Ok(out)
}

/// Resolve a rel `Target` against the rels part's own directory.
fn resolve_target(rels_part: &str, target: &str) -> String {
    let dir = rels_part.rsplit_once("/_rels/").map(|(d, _)| d).unwrap_or("");
    let target = target.trim_start_matches('/');
    let joined = if dir.is_empty() || target.starts_with(dir) || target.starts_with("xl/") {
        target.to_string()
    } else {
        format!("{dir}/{target}")
    };
    posix_normpath(&joined)
}

fn sheet_rels_part(sheet_part: &str) -> String {
    match sheet_part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{sheet_part}.rels"),
    }
}

/// Custom format-code date sniff (built-in IDs bypass this).
fn is_date_code(code: &str) -> bool {
    if code.eq_ignore_ascii_case("general") {
        return false;
    }
    // Drop quoted literals and bracket blocks (`[Red]`, `[h]`, `"T"`).
    let mut stripped = String::with_capacity(code.len());
    let mut chars = code.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            for q in chars.by_ref() {
                if q == '"' {
                    break;
                }
            }
        } else if ch == '[' {
            for q in chars.by_ref() {
                if q == ']' {
                    break;
                }
            }
        } else {
            stripped.push(ch);
        }
    }
    let l = stripped.to_lowercase();
    if l.contains('d') || l.contains('y') {
        return true;
    }
    if l.contains('h') || l.contains('s') {
        return true;
    }
    l.contains('m') && (l.contains(':') || l.contains("am") || l.contains("pm"))
}

fn styles_is_date(text: &str) -> Vec<bool> {
    let Ok(doc) = roxmltree::Document::parse(text) else {
        return Vec::new();
    };
    let mut custom: HashMap<u32, String> = HashMap::new();
    for fmt in doc.descendants().filter(|n| is_elem(*n, NS_S, "numFmt")) {
        if let (Some(id), Some(code)) = (
            fmt.attribute("numFmtId").and_then(|v| v.parse().ok()),
            fmt.attribute("formatCode"),
        ) {
            custom.insert(id, code.to_string());
        }
    }
    let mut out = Vec::new();
    for xfs in doc.descendants().filter(|n| is_elem(*n, NS_S, "cellXfs")) {
        for xf in xfs.children().filter(|n| is_elem(*n, NS_S, "xf")) {
            let id: u32 = xf.attribute("numFmtId").and_then(|v| v.parse().ok()).unwrap_or(0);
            let applied = xf.attribute("applyNumberFormat").unwrap_or("1") != "0";
            let date = applied
                && (BUILTIN_DATE_FMT_IDS.contains(&id)
                    || custom.get(&id).map(|c| is_date_code(c)).unwrap_or(false));
            out.push(date);
        }
    }
    out
}

fn shared_strings(text: &str) -> Vec<String> {
    let Ok(doc) = roxmltree::Document::parse(text) else {
        return Vec::new();
    };
    doc.descendants()
        .filter(|n| is_elem(*n, NS_S, "si"))
        .map(|si| {
            si.descendants()
                .filter(|n| is_elem(*n, NS_S, "t"))
                .filter_map(|t| t.text())
                .collect::<String>()
        })
        .collect()
}

/// Excel serial → ISO string. Date-only renders `%Y-%m-%d`, time-only
/// `%H:%M:%S`, otherwise `%Y-%m-%dT%H:%M:%S`.
fn excel_serial_to_iso(serial: f64, date1904: bool) -> Option<String> {
    if !serial.is_finite() || serial < 0.0 {
        return None;
    }
    let epoch = if date1904 {
        NaiveDate::from_ymd_opt(1904, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(1899, 12, 30)?
    };
    let mut days = serial.floor() as i64;
    let mut secs = ((serial - serial.floor()) * 86400.0).round() as i64;
    if secs == 86400 {
        days += 1;
        secs = 0;
    }
    let date = epoch.checked_add_signed(chrono::Duration::days(days))?;
    if secs == 0 {
        return Some(date.format("%Y-%m-%d").to_string());
    }
    let time = chrono::NaiveTime::from_num_seconds_from_midnight_opt(secs as u32)?;
    if days == 0 {
        Some(time.format("%H:%M:%S").to_string())
    } else {
        Some(format!(
            "{}T{}",
            date.format("%Y-%m-%d"),
            time.format("%H:%M:%S")
        ))
    }
}

fn parse_number(text: &str) -> Value {
    if !text.bytes().any(|b| b == b'.' || b == b'e' || b == b'E') {
        if let Ok(i) = text.parse::<i64>() {
            return Value::Number(i.into());
        }
        if let Ok(u) = text.parse::<u64>() {
            return Value::Number(u.into());
        }
    }
    match text.parse::<f64>() {
        Ok(f) => serde_json::Number::from_f64(f).map_or(Value::String(text.to_string()), Value::Number),
        Err(_) => Value::String(text.to_string()),
    }
}

struct Cell {
    coord: String,
    formula: Option<String>,
    value: Value,
}

fn cell_text(cell: roxmltree::Node, name: &str) -> Option<String> {
    cell.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
        .and_then(|v| v.text())
        .map(str::to_string)
}

fn decode_cell(
    cell: roxmltree::Node,
    coord: &str,
    shared: &[String],
    is_date: bool,
    date1904: bool,
) -> Result<Cell, XlsxError> {
    let raw = cell_text(cell, "v").unwrap_or_default();
    let ftext = cell_text(cell, "f").map(|s| s.trim().to_string()).unwrap_or_default();
    let formula = if ftext.is_empty() { None } else { Some(ftext) };
    let typ = cell.attribute("t").unwrap_or("");
    let cached = match typ {
        "s" => {
            let idx: usize = raw
                .parse()
                .map_err(|_| XlsxError(format!("Bad shared string index in {coord}: {raw:?}")))?;
            shared
                .get(idx)
                .cloned()
                .map(Value::String)
                .ok_or_else(|| XlsxError(format!("Shared string index out of range in {coord}: {idx}")))?
        }
        "b" => Value::Bool(matches!(raw.trim(), "1" | "true" | "TRUE")),
        "e" => {
            if raw.is_empty() {
                Value::Null
            } else {
                Value::String(raw)
            }
        }
        "str" => Value::String(raw),
        "inlineStr" => Value::String(
            cell.children()
                .find(|n| n.is_element() && n.tag_name().name() == "is")
                .map(|is| {
                    is.descendants()
                        .filter(|n| is_elem(*n, NS_S, "t"))
                        .filter_map(|t| t.text())
                        .collect::<String>()
                })
                .unwrap_or_default(),
        ),
        "d" => Value::String(raw),
        _ => {
            if raw.is_empty() {
                Value::Null
            } else if is_date {
                match raw.parse::<f64>().ok().and_then(|s| excel_serial_to_iso(s, date1904)) {
                    Some(iso) => Value::String(iso),
                    None => parse_number(&raw),
                }
            } else {
                parse_number(&raw)
            }
        }
    };
    Ok(Cell {
        coord: coord.to_string(),
        formula,
        value: cached,
    })
}

struct SheetData {
    title: String,
    rows: Vec<Vec<Value>>,
    max_row: u32,
    max_col: u32,
    dimensions: String,
    merged: Vec<String>,
    freeze_panes: Option<String>,
    autofilter: Option<String>,
    table_rids: Vec<String>,
    protected: bool,
    cells: BTreeMap<(u32, u32), Cell>,
}

fn parse_sheet(title: &str, text: &str, loaded: &Loaded) -> Result<SheetData, XlsxError> {
    let part = format!("sheet:{title}");
    let doc = parse_xml(text, &part)?;
    let mut cells: BTreeMap<(u32, u32), Cell> = BTreeMap::new();
    let mut pos: u32 = 0;
    for row in doc.descendants().filter(|n| is_elem(*n, NS_S, "row")) {
        pos += 1;
        let rnum: u32 = row
            .attribute("r")
            .and_then(|v| v.parse().ok())
            .unwrap_or(pos);
        let mut last_col: u32 = 0;
        for cell in row.children().filter(|n| is_elem(*n, NS_S, "c")) {
            let (cnum, crow) = match cell.attribute("r").and_then(split_coord) {
                Some((c, r)) => (c, r),
                None => (last_col + 1, rnum),
            };
            if cnum == 0 || crow == 0 {
                continue;
            }
            last_col = last_col.max(cnum);
            let style: usize = cell.attribute("s").and_then(|v| v.parse().ok()).unwrap_or(0);
            let is_date = loaded.xf_is_date.get(style).copied().unwrap_or(false);
            let coord = cell
                .attribute("r")
                .map(str::to_string)
                .unwrap_or_else(|| coord(cnum, crow));
            let decoded = decode_cell(cell, &coord, &loaded.shared, is_date, loaded.date1904)?;
            cells.insert((crow, cnum), decoded);
        }
    }
    let (mut max_row, mut max_col) = (1u32, 1u32);
    for (r, c) in cells.keys() {
        max_row = max_row.max(*r);
        max_col = max_col.max(*c);
    }
    if cells.is_empty() {
        max_row = 1;
        max_col = 1;
    }
    let mut rows = Vec::new();
    for r in 1..=max_row {
        let mut out = Vec::new();
        for c in 1..=max_col {
            out.push(cells.get(&(r, c)).map(|cell| cell.value.clone()).unwrap_or(Value::Null));
        }
        rows.push(out);
    }
    let dimensions = doc
        .descendants()
        .find(|n| is_elem(*n, NS_S, "dimension"))
        .and_then(|d| d.attribute("ref"))
        .map(str::to_string)
        .unwrap_or_else(|| format!("A1:{}{}", col_letters(max_col), max_row));
    let merged = doc
        .descendants()
        .filter(|n| is_elem(*n, NS_S, "mergeCell"))
        .filter_map(|m| m.attribute("ref"))
        .map(str::to_string)
        .collect();
    let freeze_panes = doc
        .descendants()
        .filter(|n| is_elem(*n, NS_S, "pane"))
        .filter_map(|p| p.attribute("topLeftCell"))
        .map(str::to_string)
        .next();
    let autofilter = doc
        .descendants()
        .find(|n| is_elem(*n, NS_S, "autoFilter"))
        .and_then(|a| a.attribute("ref"))
        .map(str::to_string);
    let table_rids = doc
        .descendants()
        .filter(|n| is_elem(*n, NS_S, "tablePart"))
        .filter_map(|t| t.attribute((NS_R, "id")))
        .map(str::to_string)
        .collect();
    let protected = doc
        .descendants()
        .find(|n| is_elem(*n, NS_S, "sheetProtection"))
        .map(|p| !matches!(p.attribute("sheet"), Some("0" | "false" | "FALSE")))
        .unwrap_or(false);
    Ok(SheetData {
        title: title.to_string(),
        rows,
        max_row,
        max_col,
        dimensions,
        merged,
        freeze_panes,
        autofilter,
        table_rids,
        protected,
        cells,
    })
}

fn load(path: &str) -> Result<Loaded, XlsxError> {
    let parts = read_zip(path)?;
    let wb_text = part_text(&parts, "xl/workbook.xml")?;
    let wb = parse_xml(&wb_text, "xl/workbook.xml")?;
    let mut sheets = Vec::new();
    for s in wb.descendants().filter(|n| is_elem(*n, NS_S, "sheet")) {
        sheets.push(SheetMeta {
            name: s.attribute("name").unwrap_or("Sheet").to_string(),
            rid: s.attribute((NS_R, "id")).unwrap_or("").to_string(),
        });
    }
    if sheets.is_empty() {
        return Err(XlsxError("Workbook contains no sheets".to_string()));
    }
    let active = wb
        .descendants()
        .filter(|n| is_elem(*n, NS_S, "workbookView"))
        .filter_map(|v| v.attribute("activeTab"))
        .filter_map(|v| v.parse::<usize>().ok())
        .next()
        .unwrap_or(0)
        .min(sheets.len() - 1);
    let mut defined_names = Vec::new();
    for dn in wb.descendants().filter(|n| is_elem(*n, NS_S, "definedName")) {
        if let Some(name) = dn.attribute("name") {
            let text = dn.descendants().filter_map(|t| t.text()).collect::<String>();
            defined_names.push((name.to_string(), text));
        }
    }
    let date1904 = wb
        .descendants()
        .find(|n| is_elem(*n, NS_S, "workbookPr"))
        .and_then(|n| n.attribute("date1904"))
        .map(|v| matches!(v, "1" | "true" | "TRUE"))
        .unwrap_or(false);
    let shared = match part_text_optional(&parts, "xl/sharedStrings.xml") {
        Some(text) => shared_strings(&text),
        None => Vec::new(),
    };
    let xf_is_date = match part_text_optional(&parts, "xl/styles.xml") {
        Some(text) => styles_is_date(&text),
        None => Vec::new(),
    };
    Ok(Loaded {
        parts,
        sheets,
        active,
        defined_names,
        date1904,
        shared,
        xf_is_date,
    })
}

fn workbook_rels(loaded: &Loaded) -> HashMap<String, String> {
    match part_text_optional(&loaded.parts, "xl/_rels/workbook.xml.rels") {
        Some(text) => parse_rels(&text, "xl/_rels/workbook.xml.rels").unwrap_or_default(),
        None => HashMap::new(),
    }
}

fn sheet_part(loaded: &Loaded, rels: &HashMap<String, String>, meta: &SheetMeta) -> Result<String, XlsxError> {
    let target = rels.get(&meta.rid).map(String::as_str).unwrap_or("");
    let full = resolve_target("xl/_rels/workbook.xml.rels", target);
    if full.is_empty() || !loaded.parts.contains_key(&full) {
        return Err(XlsxError(format!("Missing sheet part for {:?}", meta.name)));
    }
    Ok(full)
}

fn resolve_sheet<'a>(loaded: &'a Loaded, sheet: Option<&str>) -> Result<&'a SheetMeta, XlsxError> {
    match sheet {
        Some(name) => loaded
            .sheets
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| XlsxError(format!("Worksheet {name} does not exist"))),
        None => loaded
            .sheets
            .get(loaded.active)
            .ok_or_else(|| XlsxError("Workbook contains no sheets".to_string())),
    }
}

fn load_sheet(loaded: &Loaded, rels: &HashMap<String, String>, meta: &SheetMeta) -> Result<SheetData, XlsxError> {
    let part = sheet_part(loaded, rels, meta)?;
    let text = part_text(&loaded.parts, &part)?;
    parse_sheet(&meta.name, &text, loaded)
}

fn display_rows(data: &SheetData, data_only: bool) -> Vec<Vec<Value>> {
    data.rows
        .iter()
        .enumerate()
        .map(|(ri, row)| {
            row.iter()
                .enumerate()
                .map(|(ci, v)| {
                    let r = ri as u32 + 1;
                    let c = ci as u32 + 1;
                    match data.cells.get(&(r, c)) {
                        Some(cell) if !data_only => match &cell.formula {
                            Some(f) => Value::String(if f.starts_with('=') {
                                f.clone()
                            } else {
                                format!("={f}")
                            }),
                            None => v.clone(),
                        },
                        _ => v.clone(),
                    }
                })
                .collect()
        })
        .collect()
}

/// `--sheets`: inventory of every sheet plus the defined-names map.
pub fn sheets_info(path: &str) -> Result<Value, XlsxError> {
    let loaded = load(path)?;
    let rels = workbook_rels(&loaded);
    let mut sheets = Vec::new();
    for meta in &loaded.sheets {
        let data = load_sheet(&loaded, &rels, meta)?;
        let part = sheet_part(&loaded, &rels, meta)?;
        let rels_part = sheet_rels_part(&part);
        let (sheet_rels, charts) = match part_text_optional(&loaded.parts, &rels_part) {
            Some(text) => {
                let charts = count_charts(&text);
                let parsed = parse_rels(&text, &rels_part).unwrap_or_default();
                (parsed, charts)
            }
            None => (HashMap::new(), 0),
        };
        let mut tables = Map::new();
        for rid in &data.table_rids {
            if let Some(target) = sheet_rels.get(rid) {
                let dir = part.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                let full = posix_normpath(&format!("{dir}/{target}"));
                if let Some(text) = part_text_optional(&loaded.parts, &full) {
                    if let Ok(doc) = roxmltree::Document::parse(&text) {
                        if let Some(table) = doc.descendants().find(|n| is_elem(*n, NS_S, "table")) {
                            if let (Some(name), Some(rf)) =
                                (table.attribute("displayName"), table.attribute("ref"))
                            {
                                tables.insert(name.to_string(), Value::String(rf.to_string()));
                            }
                        }
                    }
                }
            }
        }
        let mut info = Map::new();
        info.insert("name".to_string(), Value::String(data.title.clone()));
        info.insert("dimensions".to_string(), Value::String(data.dimensions.clone()));
        info.insert("max_row".to_string(), Value::Number(data.max_row.into()));
        info.insert("max_col".to_string(), Value::Number(data.max_col.into()));
        info.insert(
            "merged".to_string(),
            Value::Array(data.merged.iter().map(|m| Value::String(m.clone())).collect()),
        );
        info.insert("charts".to_string(), Value::Number((charts as u64).into()));
        info.insert(
            "freeze_panes".to_string(),
            data.freeze_panes.clone().map_or(Value::Null, Value::String),
        );
        info.insert(
            "autofilter".to_string(),
            data.autofilter.clone().map_or(Value::Null, Value::String),
        );
        info.insert("tables".to_string(), Value::Object(tables));
        info.insert("protected".to_string(), Value::Bool(data.protected));
        sheets.push(Value::Object(info));
    }
    let mut names = Map::new();
    for (name, text) in &loaded.defined_names {
        names.insert(name.clone(), Value::String(text.clone()));
    }
    let mut out = Map::new();
    out.insert("sheets".to_string(), Value::Array(sheets));
    out.insert("defined_names".to_string(), Value::Object(names));
    Ok(Value::Object(out))
}

/// Count chart parts referenced by a sheet's rels (what `openpyxl` loads into
/// `ws._charts` for a normally-saved file).
fn count_charts(text: &str) -> usize {
    let Ok(doc) = roxmltree::Document::parse(text) else {
        return 0;
    };
    doc.descendants()
        .filter(|n| is_elem(*n, NS_PKG_REL, "Relationship"))
        .filter(|n| {
            n.attribute("Type")
                .map(|t| t.ends_with("/chart"))
                .unwrap_or(false)
        })
        .count()
}

/// `--json`: one sheet's rows as a JSON array of arrays.
pub fn sheet_rows_json(path: &str, sheet: Option<&str>, data_only: bool) -> Result<Value, XlsxError> {
    let loaded = load(path)?;
    let rels = workbook_rels(&loaded);
    let meta = resolve_sheet(&loaded, sheet)?;
    let data = load_sheet(&loaded, &rels, meta)?;
    let mut out = Map::new();
    out.insert("sheet".to_string(), Value::String(data.title.clone()));
    out.insert(
        "rows".to_string(),
        Value::Array(
            display_rows(&data, data_only)
                .into_iter()
                .map(Value::Array)
                .collect(),
        ),
    );
    Ok(Value::Object(out))
}

fn plain_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                let mut s = format!("{f:?}");
                if let Some(pos) = s.find('e') {
                    let (mant, exp) = s.split_at(pos);
                    let exp = &exp[1..];
                    s = if exp.starts_with('+') || exp.starts_with('-') {
                        format!("{mant}e{exp}")
                    } else {
                        format!("{mant}e+{exp}")
                    };
                }
                s
            } else {
                n.to_string()
            }
        }
        Value::String(s) => s.clone(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_default()
        }
    }
}

fn csv_field(field: &str) -> String {
    if field.contains(['"', ',', '\r', '\n']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Render display rows with `csv.writer` defaults (`,` delimiter,
/// `QUOTE_MINIMAL`, `\r\n` terminator).
pub fn rows_to_csv(rows: &[Vec<Value>]) -> String {
    let mut out = String::new();
    for row in rows {
        let line: Vec<String> = row.iter().map(plain_text).map(|s| csv_field(&s)).collect();
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    out
}

/// `--csv` to stdout: the sheet's rows as CSV text.
pub fn sheet_rows_csv(path: &str, sheet: Option<&str>, data_only: bool) -> Result<String, XlsxError> {
    let loaded = load(path)?;
    let rels = workbook_rels(&loaded);
    let meta = resolve_sheet(&loaded, sheet)?;
    let data = load_sheet(&loaded, &rels, meta)?;
    Ok(rows_to_csv(&display_rows(&data, data_only)))
}

/// `--csv --out PATH [--encoding ENC]`: write the CSV file; returns
/// `{"ok": true, "out", "rows"}`.
pub fn write_sheet_csv(
    path: &str,
    sheet: Option<&str>,
    data_only: bool,
    out: &str,
    encoding: &str,
) -> Result<Value, XlsxError> {
    let text = sheet_rows_csv(path, sheet, data_only)?;
    let rows = text.lines().count();
    let normalized = encoding.to_lowercase().replace('_', "-");
    let bytes = match normalized.as_str() {
        "utf-8" | "utf8" => text.into_bytes(),
        "utf-8-sig" => {
            let mut b = vec![0xEF, 0xBB, 0xBF];
            b.extend_from_slice(text.as_bytes());
            b
        }
        "ascii" => {
            if !text.is_ascii() {
                return Err(XlsxError(format!(
                    "Cannot encode CSV as ascii for --out {out:?}"
                )));
            }
            text.into_bytes()
        }
        _ => {
            return Err(XlsxError(format!(
                "Unsupported encoding for --out: {encoding} (expected utf-8)"
            )));
        }
    };
    std::fs::write(out, bytes).map_err(|e| XlsxError(e.to_string()))?;
    let mut result = Map::new();
    result.insert("ok".to_string(), Value::Bool(true));
    result.insert("out".to_string(), Value::String(out.to_string()));
    result.insert("rows".to_string(), Value::Number((rows as u64).into()));
    Ok(Value::Object(result))
}

/// `--formulas`: every formula cell with its cached value.
pub fn formulas(path: &str, sheet: Option<&str>) -> Result<Value, XlsxError> {
    let loaded = load(path)?;
    let rels = workbook_rels(&loaded);
    let mut out = Vec::new();
    let selected: Vec<&SheetMeta> = match sheet {
        Some(name) => vec![resolve_sheet(&loaded, Some(name))?],
        None => loaded.sheets.iter().collect(),
    };
    for meta in selected {
        let data = load_sheet(&loaded, &rels, meta)?;
        let mut coords: Vec<(u32, u32)> = data.cells.keys().copied().collect();
        coords.sort();
        for key in coords {
            let cell = &data.cells[&key];
            if let Some(f) = &cell.formula {
                let formula = if f.starts_with('=') { f.clone() } else { format!("={f}") };
                let mut entry = Map::new();
                entry.insert("sheet".to_string(), Value::String(data.title.clone()));
                entry.insert("cell".to_string(), Value::String(cell.coord.clone()));
                entry.insert("formula".to_string(), Value::String(formula));
                entry.insert("cached".to_string(), cell.value.clone());
                out.push(Value::Object(entry));
            }
        }
    }
    let mut result = Map::new();
    result.insert("formulas".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

/// `--notes`: legacy cell comments across sheets.
pub fn notes(path: &str, sheet: Option<&str>) -> Result<Value, XlsxError> {
    let loaded = load(path)?;
    let rels = workbook_rels(&loaded);
    let selected: Vec<&SheetMeta> = match sheet {
        Some(name) => vec![resolve_sheet(&loaded, Some(name))?],
        None => loaded.sheets.iter().collect(),
    };
    let mut out: Vec<(usize, u32, u32, Value)> = Vec::new();
    for (si, meta) in selected.iter().enumerate() {
        let part = sheet_part(&loaded, &rels, meta)?;
        let rels_part = sheet_rels_part(&part);
        let sheet_rels = match part_text_optional(&loaded.parts, &rels_part) {
            Some(text) => parse_rels(&text, &rels_part).unwrap_or_default(),
            None => HashMap::new(),
        };
        for target in sheet_rels.values() {
            if !target.ends_with(".xml") {
                continue;
            }
            let dir = part.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            let full = posix_normpath(&format!("{dir}/{target}"));
            let Some(text) = part_text_optional(&loaded.parts, &full) else {
                continue;
            };
            let Ok(doc) = roxmltree::Document::parse(&text) else {
                continue;
            };
            // Legacy comments only (threadedComment parts carry no
            // `commentList`; they fall out here naturally).
            if doc
                .descendants()
                .find(|n| is_elem(*n, NS_S, "commentList"))
                .is_none()
            {
                continue;
            }
            let authors: Vec<String> = doc
                .descendants()
                .filter(|n| is_elem(*n, NS_S, "author"))
                .map(|a| a.text().unwrap_or("").to_string())
                .collect();
            for comment in doc.descendants().filter(|n| is_elem(*n, NS_S, "comment")) {
                let ref_ = match comment.attribute("ref") {
                    Some(r) => r,
                    None => continue,
                };
                let Some((c, row)) = split_coord(ref_) else {
                    continue;
                };
                let author_id = comment
                    .attribute("authorId")
                    .and_then(|v| v.parse::<usize>().ok());
                let body: String = comment
                    .descendants()
                    .filter(|n| is_elem(*n, NS_S, "t"))
                    .filter_map(|t| t.text())
                    .collect();
                let mut entry = Map::new();
                entry.insert("sheet".to_string(), Value::String(meta.name.clone()));
                entry.insert("cell".to_string(), Value::String(ref_.to_string()));
                entry.insert("text".to_string(), Value::String(body));
                entry.insert(
                    "author".to_string(),
                    author_id
                        .and_then(|i| authors.get(i).cloned())
                        .map_or(Value::Null, Value::String),
                );
                out.push((*si, row, c, Value::Object(entry)));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut result = Map::new();
    result.insert(
        "notes".to_string(),
        Value::Array(out.into_iter().map(|(_, _, _, v)| v).collect()),
    );
    Ok(Value::Object(result))
}

/// `--names`: the workbook defined-names map.
pub fn defined_names(path: &str) -> Result<Value, XlsxError> {
    let loaded = load(path)?;
    let mut names = Map::new();
    for (name, text) in &loaded.defined_names {
        names.insert(name.clone(), Value::String(text.clone()));
    }
    let mut out = Map::new();
    out.insert("defined_names".to_string(), Value::Object(names));
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn col_letters_roundtrip() {
        assert_eq!(col_letters(1), "A");
        assert_eq!(col_letters(26), "Z");
        assert_eq!(col_letters(27), "AA");
        assert_eq!(split_coord("AB7"), Some((28, 7)));
        assert_eq!(col_index("AB7"), 27);
    }

    #[test]
    fn excel_epoch_spot_check() {
        assert_eq!(
            excel_serial_to_iso(44927.0, false).as_deref(),
            Some("2023-01-01")
        );
        assert_eq!(
            excel_serial_to_iso(44927.5, false).as_deref(),
            Some("2023-01-01T12:00:00")
        );
        assert_eq!(excel_serial_to_iso(0.5, false).as_deref(), Some("12:00:00"));
    }

    #[test]
    fn csv_quoting_minimal() {
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(plain_text(&Value::Bool(true)), "True");
        assert_eq!(plain_text(&Value::Null), "");
    }
}
