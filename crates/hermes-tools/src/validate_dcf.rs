//! DCF model validation (optional-skills finance row).
//!
//! PARITY: `optional-skills/finance/dcf-model/scripts/validate_dcf.py` @ a6d60ed
//! (291 LOC, whole script).
//!
//! The script validates an Excel DCF model: required sheets, cached formula
//! errors, terminal-growth < WACC, WACC in 5%-20%, and terminal-value share
//! of enterprise value in 40%-80%. This module is the same observable
//! behavior in Rust: same sheet names, same error markers, same row/column
//! windows, same thresholds, same message text.
//!
//! PORT SEAMS (documented divergences):
//! - `openpyxl` (data_only False/True workbooks) has no Rust analog. The
//!   port reads the raw OOXML package with the crate's existing `zip` +
//!   `roxmltree` pair (same pair `read_extract` uses): a `<f>` child marks
//!   a formula (upstream `=...`), the cached `<v>`/shared/inline text is
//!   the data_only=True value. Hidden sheets are still validated (upstream
//!   `sheetnames` includes them; only `read_extract` skips hidden sheets).
//! - The `openpyxl not installed` ImportError arm is unreachable here:
//!   `zip`/`roxmltree` are compiled in. A non-zip file maps to the same
//!   ERROR shape the script's `main` except-branch prints
//!   (`{"file","status":"ERROR","error"}` via [`error_json`]).
//! - `datetime.now().isoformat()` is `chrono::Local::now().naive_local()`
//!   with microsecond precision (same shape the agent trajectory stamps).
//! - Python `bool` is an `int` subclass; the port never treats `t="b"`
//!   cells as numeric, matching the upstream `0 < True < 1 == False`
//!   outcome for the growth/WACC windows.
//! - Upstream `f"{x:.2%}"`/`f"{x:.1%}"` render as `x*100` with 2/1
//!   decimals here; rounding of a trailing half-point may differ in the
//!   last digit (Rust round-half-away vs Python round-half-even).
//! - The script `main()` argv handling (print JSON, optional output file,
//!   exit 0 on PASS else 1) is a caller concern: [`validate_dcf_model`]
//!   returns the results, [`ValidationResults::to_json`] renders them, and
//!   [`error_json`] renders the ERROR branch. Exit codes stay with the CLI.
//!
//! Limits: `.xlsx` only (upstream `openpyxl` likewise does not read legacy
//! `.xls` workbooks); `t="str"` cached formula strings stay strings and
//! never count as adjacent numerics.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// Upstream `required_sheets` (check_sheet_structure).
pub const REQUIRED_SHEETS: [&str; 3] = ["DCF", "WACC", "Sensitivity"];

/// Upstream `excel_errors` (check_formula_errors), in upstream order.
pub const EXCEL_ERRORS: [&str; 7] = [
    "#VALUE!", "#DIV/0!", "#REF!", "#NAME?", "#NULL!", "#NUM!", "#N/A",
];

const WACC_MIN: f64 = 0.05;
const WACC_MAX: f64 = 0.20;
const TV_HIGH: f64 = 0.80;
const TV_LOW: f64 = 0.40;

/// Upstream search windows: growth/WACC scan `max_row=100, max_col=20`,
/// terminal-value scan `max_row=200, max_col=20`, adjacent offsets 1..=4.
const SCAN_ROWS_SHORT: u32 = 100;
const SCAN_ROWS_LONG: u32 = 200;
const SCAN_COLS: u32 = 20;

/// Upstream `validate_all` result dict.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidationResults {
    pub file: String,
    pub validation_date: String,
    pub status: String,
    pub error_count: usize,
    pub warning_count: usize,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub info: Vec<String>,
}

impl ValidationResults {
    /// Upstream results dict (`json.dumps(results)` in `main`).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "file": self.file,
            "validation_date": self.validation_date,
            "status": self.status,
            "error_count": self.error_count,
            "warning_count": self.warning_count,
            "errors": self.errors,
            "warnings": self.warnings,
            "info": self.info,
        })
    }
}

/// Upstream `main` except-branch payload
/// (`{'file','status':'ERROR','error'}`).
pub fn error_json(file: &str, error: &str) -> serde_json::Value {
    serde_json::json!({
        "file": file,
        "status": "ERROR",
        "error": error,
    })
}

#[derive(Debug, Clone)]
struct Cell {
    coord: String,
    display: String,
    is_string: bool,
    numeric: Option<f64>,
    has_formula: bool,
}

#[derive(Debug, Clone, Default)]
struct Sheet {
    cells: HashMap<(u32, u32), Cell>,
}

/// Upstream `DCFModelValidator`.
#[derive(Debug)]
pub struct DcfModelValidator {
    excel_path: String,
    sheet_order: Vec<String>,
    sheets: HashMap<String, Sheet>,
    errors: Vec<String>,
    warnings: Vec<String>,
    info: Vec<String>,
}

impl DcfModelValidator {
    /// Upstream `__init__`: missing path is `FileNotFoundError`.
    pub fn new(excel_path: &str) -> Result<Self, String> {
        if !Path::new(excel_path).exists() {
            return Err(format!("File not found: {excel_path}"));
        }
        let (sheet_order, sheets) = load_workbook(excel_path)?;
        Ok(Self {
            excel_path: excel_path.to_string(),
            sheet_order,
            sheets,
            errors: Vec::new(),
            warnings: Vec::new(),
            info: Vec::new(),
        })
    }

    /// Upstream `validate_all`.
    pub fn validate_all(&mut self) -> ValidationResults {
        self.check_sheet_structure();
        self.check_formula_errors();
        self.check_dcf_logic();
        let status = if self.errors.is_empty() {
            "PASS"
        } else {
            "FAIL"
        };
        ValidationResults {
            file: self.excel_path.clone(),
            validation_date: chrono::Local::now()
                .naive_local()
                .format("%Y-%m-%dT%H:%M:%S%.6f")
                .to_string(),
            status: status.to_string(),
            error_count: self.errors.len(),
            warning_count: self.warnings.len(),
            errors: self.errors.clone(),
            warnings: self.warnings.clone(),
            info: self.info.clone(),
        }
    }

    /// Upstream `check_sheet_structure`.
    pub fn check_sheet_structure(&mut self) {
        for sheet in REQUIRED_SHEETS {
            if self.sheets.contains_key(sheet) {
                self.info.push(format!("Found sheet: {sheet}"));
            } else {
                self.warnings
                    .push(format!("Recommended sheet missing: {sheet}"));
            }
        }
    }

    /// Upstream `check_formula_errors`; returns the per-marker locations
    /// plus the total, like the `(error_details, total_errors)` tuple.
    pub fn check_formula_errors(&mut self) -> (HashMap<String, Vec<String>>, usize) {
        let mut details: HashMap<String, Vec<String>> = HashMap::new();
        for err in EXCEL_ERRORS {
            details.insert(err.to_string(), Vec::new());
        }
        let mut total_formulas: usize = 0;
        let mut total_errors: usize = 0;
        let mut hits: Vec<(String, String)> = Vec::new();
        for name in &self.sheet_order {
            let Some(sheet) = self.sheets.get(name) else {
                continue;
            };
            let mut coords: Vec<(u32, u32)> = sheet.cells.keys().cloned().collect();
            coords.sort();
            for key in coords {
                let Some(cell) = sheet.cells.get(&key) else {
                    continue;
                };
                if cell.has_formula {
                    total_formulas += 1;
                }
                if cell.is_string && !cell.display.is_empty() {
                    for err in EXCEL_ERRORS {
                        if cell.display.contains(err) {
                            let location = format!("{}!{}", name, cell.coord);
                            hits.push((err.to_string(), location));
                            break;
                        }
                    }
                }
            }
        }
        for (err, location) in hits {
            if let Some(list) = details.get_mut(&err) {
                list.push(location.clone());
            }
            total_errors += 1;
            self.errors.push(format!("{err} at {location}"));
        }
        self.info.push(format!("Total formulas: {total_formulas}"));
        if total_errors == 0 {
            self.info.push("✓ No formula errors found".to_string());
        } else {
            self.errors
                .push(format!("Total formula errors: {total_errors}"));
        }
        (details, total_errors)
    }

    /// Upstream `check_dcf_logic`.
    pub fn check_dcf_logic(&mut self) {
        self.check_terminal_growth_vs_wacc();
        self.check_wacc_range();
        self.check_terminal_value_proportion();
    }

    /// Upstream `_check_terminal_growth_vs_wacc`.
    fn check_terminal_growth_vs_wacc(&mut self) {
        let Some(sheet) = self.sheets.get("DCF") else {
            self.warnings.push("DCF sheet not found".to_string());
            return;
        };
        let mut terminal_growth: Option<f64> = None;
        let mut wacc: Option<f64> = None;
        for row in 1..=SCAN_ROWS_SHORT {
            for col in 0..SCAN_COLS {
                let Some(cell) = sheet.cells.get(&(row, col)) else {
                    continue;
                };
                if !cell.is_string || cell.display.is_empty() {
                    continue;
                }
                let lowered = cell.display.to_lowercase();
                if lowered.contains("terminal") && lowered.contains("growth") {
                    for offset in 1..=4 {
                        if let Some(adj) = sheet.cells.get(&(row, col + offset)) {
                            if let Some(v) = adj.numeric {
                                if v > 0.0 && v < 1.0 {
                                    terminal_growth = Some(v);
                                    break;
                                }
                            }
                        }
                    }
                }
                // Upstream guards WACC with `wacc is None` (first match wins).
                if lowered.contains("wacc") && wacc.is_none() {
                    for offset in 1..=4 {
                        if let Some(adj) = sheet.cells.get(&(row, col + offset)) {
                            if let Some(v) = adj.numeric {
                                if v > 0.0 && v < 1.0 {
                                    wacc = Some(v);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        match (terminal_growth, wacc) {
            (Some(tg), Some(w)) => {
                if tg >= w {
                    self.errors.push(format!(
                        "CRITICAL: Terminal growth ({}) >= WACC ({}). This creates infinite value and is mathematically invalid.",
                        fmt_pct2(tg),
                        fmt_pct2(w)
                    ));
                } else {
                    self.info.push(format!(
                        "✓ Terminal growth ({}) < WACC ({})",
                        fmt_pct2(tg),
                        fmt_pct2(w)
                    ));
                }
            }
            _ => {
                self.warnings
                    .push("Could not locate terminal growth and WACC values".to_string());
            }
        }
    }

    /// Upstream `_check_wacc_range` (`WACC` sheet, else `DCF`).
    fn check_wacc_range(&mut self) {
        let sheet_name = if self.sheets.contains_key("WACC") {
            "WACC"
        } else {
            "DCF"
        };
        let Some(sheet) = self.sheets.get(sheet_name) else {
            self.warnings
                .push("Could not locate WACC value".to_string());
            return;
        };
        let mut wacc: Option<f64> = None;
        for row in 1..=SCAN_ROWS_SHORT {
            for col in 0..SCAN_COLS {
                let Some(cell) = sheet.cells.get(&(row, col)) else {
                    continue;
                };
                if !cell.is_string || cell.display.is_empty() {
                    continue;
                }
                if cell.display.to_lowercase().contains("wacc") {
                    for offset in 1..=4 {
                        if let Some(adj) = sheet.cells.get(&(row, col + offset)) {
                            if let Some(v) = adj.numeric {
                                if v > 0.0 && v < 1.0 {
                                    wacc = Some(v);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        match wacc {
            Some(w) => {
                if w < WACC_MIN || w > WACC_MAX {
                    self.warnings.push(format!(
                        "WACC ({}) is outside typical range (5%-20%). Verify calculation.",
                        fmt_pct2(w)
                    ));
                } else {
                    self.info
                        .push(format!("✓ WACC ({}) in reasonable range", fmt_pct2(w)));
                }
            }
            None => {
                self.warnings
                    .push("Could not locate WACC value".to_string());
            }
        }
    }

    /// Upstream `_check_terminal_value_proportion`.
    fn check_terminal_value_proportion(&mut self) {
        let Some(sheet) = self.sheets.get("DCF") else {
            self.warnings.push(
                "Could not validate terminal value proportion: DCF sheet not found".to_string(),
            );
            return;
        };
        let mut terminal_value: Option<f64> = None;
        let mut enterprise_value: Option<f64> = None;
        for row in 1..=SCAN_ROWS_LONG {
            for col in 0..SCAN_COLS {
                let Some(cell) = sheet.cells.get(&(row, col)) else {
                    continue;
                };
                if !cell.is_string || cell.display.is_empty() {
                    continue;
                }
                let lowered = cell.display.to_lowercase();
                if lowered.contains("terminal")
                    && lowered.contains("value")
                    && lowered.contains("pv")
                {
                    for offset in 1..=4 {
                        if let Some(adj) = sheet.cells.get(&(row, col + offset)) {
                            if let Some(v) = adj.numeric {
                                if v > 0.0 {
                                    terminal_value = Some(v);
                                    break;
                                }
                            }
                        }
                    }
                }
                if lowered.contains("enterprise") && lowered.contains("value") {
                    for offset in 1..=4 {
                        if let Some(adj) = sheet.cells.get(&(row, col + offset)) {
                            if let Some(v) = adj.numeric {
                                if v > 0.0 {
                                    enterprise_value = Some(v);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        match (terminal_value, enterprise_value) {
            (Some(tv), Some(ev)) if ev > 0.0 => {
                let proportion = tv / ev;
                if proportion > TV_HIGH {
                    self.warnings.push(format!(
                        "Terminal value is {} of EV (typically should be 50-70%). Model may be over-reliant on terminal assumptions.",
                        fmt_pct1(proportion)
                    ));
                } else if proportion < TV_LOW {
                    self.warnings.push(format!(
                        "Terminal value is {} of EV (typically should be 50-70%). Check if terminal assumptions are too conservative.",
                        fmt_pct1(proportion)
                    ));
                } else {
                    self.info.push(format!(
                        "✓ Terminal value is {} of EV",
                        fmt_pct1(proportion)
                    ));
                }
            }
            _ => {
                self.warnings
                    .push("Could not locate terminal value and enterprise value".to_string());
            }
        }
    }
}

/// Upstream `validate_dcf_model`.
pub fn validate_dcf_model(excel_path: &str) -> Result<ValidationResults, String> {
    let mut validator = DcfModelValidator::new(excel_path)?;
    Ok(validator.validate_all())
}

fn fmt_pct2(v: f64) -> String {
    format!("{:.2}%", v * 100.0)
}

fn fmt_pct1(v: f64) -> String {
    format!("{:.1}%", v * 100.0)
}

fn load_workbook(path: &str) -> Result<(Vec<String>, HashMap<String, Sheet>), String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut zf =
        zip::ZipArchive::new(BufReader::new(file)).map_err(|e| format!("Not a valid XLSX: {e}"))?;
    let names: HashSet<String> = zf.file_names().map(|s| s.to_string()).collect();
    let wb_bytes = read_part(&mut zf, "xl/workbook.xml").ok_or_else(|| {
        if names.contains("xl/workbook.xml") {
            "Not a valid XLSX: unreadable xl/workbook.xml".to_string()
        } else {
            "Missing xl/workbook.xml".to_string()
        }
    })?;
    let wb_text = String::from_utf8_lossy(&wb_bytes).into_owned();
    let wb = roxmltree::Document::parse(&wb_text)
        .map_err(|e| format!("Malformed XML in xl/workbook.xml: {e}"))?;
    let rels = read_rels(&mut zf);
    let shared = read_shared(&mut zf);

    let mut order: Vec<String> = Vec::new();
    let mut targets: Vec<(String, String)> = Vec::new();
    for sheet in wb.descendants().filter(|n| {
        n.is_element() && n.tag_name().namespace() == Some(NS_S) && n.tag_name().name() == "sheet"
    }) {
        let name = sheet.attribute("name").unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let rid = sheet.attribute((NS_R, "id")).unwrap_or("").to_string();
        order.push(name.clone());
        targets.push((name, rid));
    }
    let mut sheets: HashMap<String, Sheet> = HashMap::new();
    for (name, rid) in targets {
        let target = rels.get(&rid).cloned().unwrap_or_default();
        let target = target.trim_start_matches('/').to_string();
        let full = if target.starts_with("xl/") {
            target
        } else if target.is_empty() {
            String::new()
        } else {
            format!("xl/{target}")
        };
        let part = posix_normpath(&full);
        let Some(bytes) = read_part(&mut zf, &part) else {
            sheets.insert(name, Sheet::default());
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            sheets.insert(name, Sheet::default());
            continue;
        };
        sheets.insert(
            name,
            Sheet {
                cells: parse_sheet(&text, &shared),
            },
        );
    }
    // Workbook with no sheets still validates (every required sheet warns).
    Ok((order, sheets))
}

type ZipReader = zip::ZipArchive<BufReader<File>>;

fn read_part(zf: &mut ZipReader, name: &str) -> Option<Vec<u8>> {
    let mut entry = zf.by_name(name).ok()?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn read_rels(zf: &mut ZipReader) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(bytes) = read_part(zf, "xl/_rels/workbook.xml.rels") else {
        return out;
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return out;
    };
    let Ok(doc) = roxmltree::Document::parse(&text) else {
        return out;
    };
    for rel in doc.descendants().filter(|n| {
        n.is_element()
            && n.tag_name().namespace() == Some(NS_PKG_REL)
            && n.tag_name().name() == "Relationship"
    }) {
        if let Some(id) = rel.attribute("Id") {
            out.insert(
                id.to_string(),
                rel.attribute("Target").unwrap_or("").to_string(),
            );
        }
    }
    out
}

fn read_shared(zf: &mut ZipReader) -> Vec<String> {
    let Some(bytes) = read_part(zf, "xl/sharedStrings.xml") else {
        return Vec::new();
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Vec::new();
    };
    let Ok(doc) = roxmltree::Document::parse(&text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for si in doc.descendants().filter(|n| {
        n.is_element() && n.tag_name().namespace() == Some(NS_S) && n.tag_name().name() == "si"
    }) {
        let text: String = si
            .descendants()
            .filter(|n| {
                n.is_element()
                    && n.tag_name().namespace() == Some(NS_S)
                    && n.tag_name().name() == "t"
            })
            .filter_map(|t| t.text())
            .collect();
        out.push(text);
    }
    out
}

fn parse_sheet(xml: &str, shared: &[String]) -> HashMap<(u32, u32), Cell> {
    let mut cells = HashMap::new();
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return cells;
    };
    for cell in doc.descendants().filter(|n| {
        n.is_element() && n.tag_name().namespace() == Some(NS_S) && n.tag_name().name() == "c"
    }) {
        let Some(r) = cell.attribute("r") else {
            continue;
        };
        let Some((row, col)) = parse_ref(r) else {
            continue;
        };
        let t = cell.attribute("t").unwrap_or("");
        let has_formula = cell
            .children()
            .any(|n| n.is_element() && n.tag_name().name() == "f");
        let v_text = cell
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "v")
            .and_then(|v| v.text())
            .unwrap_or("")
            .to_string();
        let (display, is_string, numeric) = match t {
            "s" => {
                let display = v_text
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| shared.get(i).cloned())
                    .unwrap_or_default();
                (display, true, None)
            }
            "inlineStr" => {
                let text: String = cell
                    .children()
                    .find(|n| n.is_element() && n.tag_name().name() == "is")
                    .map(|is_node| {
                        is_node
                            .descendants()
                            .filter(|n| n.is_element() && n.tag_name().name() == "t")
                            .filter_map(|t| t.text())
                            .collect()
                    })
                    .unwrap_or_default();
                (text, true, None)
            }
            "b" => {
                let display = if matches!(v_text.trim(), "1" | "true" | "TRUE") {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                };
                (display, false, None)
            }
            "e" => (v_text.clone(), !v_text.is_empty(), None),
            "str" => (v_text.clone(), true, None),
            _ => {
                if v_text.trim().is_empty() {
                    (String::new(), false, None)
                } else if let Ok(n) = v_text.trim().parse::<f64>() {
                    (v_text.clone(), false, Some(n))
                } else {
                    (v_text.clone(), true, None)
                }
            }
        };
        cells.insert(
            (row, col),
            Cell {
                coord: r.to_string(),
                display,
                is_string,
                numeric,
                has_formula,
            },
        );
    }
    cells
}

/// 0-based column plus 1-based row from an `A1` reference.
fn parse_ref(r: &str) -> Option<(u32, u32)> {
    let split = r.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = r.split_at(split);
    if letters.is_empty() || digits.is_empty() {
        return None;
    }
    let mut col: u32 = 0;
    for ch in letters.chars() {
        if !ch.is_ascii_alphabetic() {
            return None;
        }
        col = col * 26 + (ch.to_ascii_uppercase() as u32 - 'A' as u32) + 1;
    }
    let row: u32 = digits.parse().ok()?;
    if row == 0 {
        return None;
    }
    Some((row, col - 1))
}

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
