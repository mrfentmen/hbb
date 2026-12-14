//! Upstream-derived parity oracles for the DCF validator, mirroring
//! `optional-skills/finance/dcf-model/scripts/validate_dcf.py` @ a6d60ed
//! (`DCFModelValidator`, `validate_dcf_model`, `main`).
//!
//! Fixtures are minimal `.xlsx` packages built with `zip` (same technique
//! as `parity_read_extract`): shared strings for labels, numeric `<v>`
//! cells for rates/values, `t="e"` cached errors, `<f>` formula markers.
//! Tier: `unit`.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;

use hermes_tools::validate_dcf::{error_json, validate_dcf_model, DcfModelValidator};

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

static CTR: AtomicU64 = AtomicU64::new(0);

fn tmp(name: &str) -> PathBuf {
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("vcf_{n}_{name}"))
}

fn write_xlsx(
    path: &PathBuf,
    workbook: &str,
    rels: &str,
    shared: Option<&str>,
    sheets: &[(&str, &str)],
) {
    let file = std::fs::File::create(path).expect("create xlsx");
    let mut zf = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zf.start_file("xl/workbook.xml", opts).unwrap();
    zf.write_all(workbook.as_bytes()).unwrap();
    zf.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
    zf.write_all(rels.as_bytes()).unwrap();
    if let Some(s) = shared {
        zf.start_file("xl/sharedStrings.xml", opts).unwrap();
        zf.write_all(s.as_bytes()).unwrap();
    }
    for (part, xml) in sheets {
        zf.start_file(part, opts).unwrap();
        zf.write_all(xml.as_bytes()).unwrap();
    }
    zf.finish().unwrap();
}

fn shared_xml(strings: &[&str]) -> String {
    let mut out = format!(
        "<sst xmlns=\"{NS_S}\" count=\"{}\" uniqueCount=\"{}\">",
        strings.len(),
        strings.len()
    );
    for s in strings {
        out.push_str(&format!("<si><t>{s}</t></si>"));
    }
    out.push_str("</sst>");
    out
}

fn workbook_xml(names: &[&str]) -> String {
    let mut out = format!("<workbook xmlns=\"{NS_S}\" xmlns:r=\"{NS_R}\"><sheets>");
    for (i, n) in names.iter().enumerate() {
        out.push_str(&format!(
            "<sheet name=\"{n}\" sheetId=\"{}\" r:id=\"rId{}\"/>",
            i + 1,
            i + 1
        ));
    }
    out.push_str("</sheets></workbook>");
    out
}

fn rels_xml(n: usize) -> String {
    let mut out = String::from(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for i in 1..=n {
        out.push_str(&format!(
            "<Relationship Id=\"rId{i}\" Target=\"worksheets/sheet{i}.xml\" Type=\"x\"/>"
        ));
    }
    out.push_str("</Relationships>");
    out
}

fn sheet_xml(cells: &[String]) -> String {
    format!(
        "<worksheet xmlns=\"{NS_S}\"><sheetData><row r=\"1\">{}</row></sheetData></worksheet>",
        cells.join("")
    )
}

fn c_shared(coord: &str, idx: usize) -> String {
    format!("<c r=\"{coord}\" t=\"s\"><v>{idx}</v></c>")
}

fn c_num(coord: &str, v: f64) -> String {
    format!("<c r=\"{coord}\"><v>{v}</v></c>")
}

fn c_formula_num(coord: &str, formula: &str, cached: f64) -> String {
    format!("<c r=\"{coord}\"><f>{formula}</f><v>{cached}</v></c>")
}

fn c_formula_err(coord: &str, formula: &str, err: &str) -> String {
    format!("<c r=\"{coord}\" t=\"e\"><f>{formula}</f><v>{err}</v></c>")
}

/// Build a workbook; `sheets` maps sheet name -> cell XML list. Shared
/// strings are collected in order; callers pass indexes via `c_shared`.
fn build(path: &PathBuf, names: &[&str], parts: Vec<String>, shared: Option<String>) {
    let wb = workbook_xml(names);
    let rels = rels_xml(names.len());
    let mut sheets: Vec<(String, String)> = Vec::new();
    for (i, xml) in parts.into_iter().enumerate() {
        sheets.push((format!("xl/worksheets/sheet{}.xml", i + 1), xml));
    }
    let refs: Vec<(&str, &str)> = sheets
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    write_xlsx(path, &wb, &rels, shared.as_deref(), &refs);
}

// ORACLE: `__init__` FileNotFoundError arm.
#[test]
fn missing_file_is_not_found() {
    let err = validate_dcf_model("/nonexistent-dir/missing-model.xlsx").expect_err("must err");
    assert!(err.contains("File not found"), "{err}");
    let err = DcfModelValidator::new("/nonexistent-dir/missing-model.xlsx").expect_err("must err");
    assert!(err.contains("File not found"), "{err}");
}

// ORACLE: `check_sheet_structure` recommends DCF/WACC/Sensitivity.
#[test]
fn sheet_structure_found_and_missing() {
    // Only DCF present: WACC + Sensitivity warn, DCF infos.
    let shared = shared_xml(&["x"]);
    let p = tmp("sheets.xlsx");
    build(
        &p,
        &["DCF"],
        vec![sheet_xml(&[c_shared("A1", 0)])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results.info.iter().any(|m| m == "Found sheet: DCF"),
        "{:?}",
        results.info
    );
    assert!(
        results
            .warnings
            .iter()
            .any(|m| m == "Recommended sheet missing: WACC"),
        "{:?}",
        results.warnings
    );
    assert!(
        results
            .warnings
            .iter()
            .any(|m| m == "Recommended sheet missing: Sensitivity"),
        "{:?}",
        results.warnings
    );
    let _ = std::fs::remove_file(&p);

    // All three present: no missing warnings.
    let shared = shared_xml(&["x"]);
    let p = tmp("sheets-full.xlsx");
    build(
        &p,
        &["DCF", "WACC", "Sensitivity"],
        vec![
            sheet_xml(&[c_shared("A1", 0)]),
            sheet_xml(&[c_shared("A1", 0)]),
            sheet_xml(&[c_shared("A1", 0)]),
        ],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        !results
            .warnings
            .iter()
            .any(|m| m.contains("Recommended sheet missing")),
        "{:?}",
        results.warnings
    );
    let _ = std::fs::remove_file(&p);
}

// ORACLE: `check_formula_errors` clean path (Total formulas + check mark).
#[test]
fn clean_formulas_pass_with_count() {
    // Labels avoid DCF-logic keywords so only the formula count is asserted.
    let shared = shared_xml(&["hello"]);
    let p = tmp("clean.xlsx");
    build(
        &p,
        &["DCF", "WACC", "Sensitivity"],
        vec![
            sheet_xml(&[c_shared("A1", 0), c_formula_num("B1", "A1+A1", 5.0)]),
            sheet_xml(&[c_num("A1", 1.0)]),
            sheet_xml(&[c_num("A1", 2.0)]),
        ],
        Some(shared),
    );
    let mut v = DcfModelValidator::new(&p.to_string_lossy()).expect("open");
    let (details, total) = v.check_formula_errors();
    // Upstream returns `total_errors` (0 here), not `total_formulas`; the
    // formula count reaches the caller through the `Total formulas` info line.
    assert_eq!(total, 0);
    assert!(details.values().all(|l| l.is_empty()));
    let results = v.validate_all();
    assert!(
        results.info.iter().any(|m| m == "Total formulas: 1"),
        "{:?}",
        results.info
    );
    let _ = std::fs::remove_file(&p);
}

// ORACLE: `check_formula_errors` error path ("{err} at {sheet}!{coord}").
#[test]
fn cached_error_fails_with_location() {
    let shared = shared_xml(&["hello"]);
    let p = tmp("err.xlsx");
    build(
        &p,
        &["DCF"],
        vec![sheet_xml(&[
            c_shared("A1", 0),
            c_formula_err("B2", "A1/0", "#DIV/0!"),
        ])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert_eq!(results.status, "FAIL");
    assert!(
        results.errors.iter().any(|m| m == "#DIV/0! at DCF!B2"),
        "{:?}",
        results.errors
    );
    assert!(
        results
            .errors
            .iter()
            .any(|m| m == "Total formula errors: 1"),
        "{:?}",
        results.errors
    );
    assert_eq!(results.error_count, results.errors.len());
    let _ = std::fs::remove_file(&p);
}

// ORACLE: `_check_terminal_growth_vs_wacc` critical arm.
#[test]
fn terminal_growth_above_wacc_is_critical() {
    // DCF: Terminal Growth 8% (B1), WACC 7% (B2).
    let shared = shared_xml(&["Terminal Growth", "WACC"]);
    let p = tmp("tg-crit.xlsx");
    build(
        &p,
        &["DCF"],
        vec![sheet_xml(&[
            c_shared("A1", 0),
            c_num("B1", 0.08),
            c_shared("A2", 1),
            c_num("B2", 0.07),
        ])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results
            .errors
            .iter()
            .any(|m| m.contains("CRITICAL: Terminal growth (8.00%) >= WACC (7.00%)")),
        "{:?}",
        results.errors
    );
    assert_eq!(results.status, "FAIL");
    let _ = std::fs::remove_file(&p);
}

// ORACLE: `_check_terminal_growth_vs_wacc` ok arm.
#[test]
fn terminal_growth_below_wacc_infos() {
    let shared = shared_xml(&["Terminal Growth", "WACC"]);
    let p = tmp("tg-ok.xlsx");
    build(
        &p,
        &["DCF"],
        vec![sheet_xml(&[
            c_shared("A1", 0),
            c_num("B1", 0.03),
            c_shared("A2", 1),
            c_num("B2", 0.09),
        ])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results
            .info
            .iter()
            .any(|m| m == "✓ Terminal growth (3.00%) < WACC (9.00%)"),
        "{:?}",
        results.info
    );
    let _ = std::fs::remove_file(&p);
}

// ORACLE: `_check_wacc_range` inside/outside/missing arms.
#[test]
fn wacc_range_arms() {
    // In range (WACC sheet drives the check when present).
    let shared = shared_xml(&["WACC"]);
    let p = tmp("wacc-ok.xlsx");
    build(
        &p,
        &["WACC"],
        vec![sheet_xml(&[c_shared("A1", 0), c_num("B1", 0.09)])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results
            .info
            .iter()
            .any(|m| m == "✓ WACC (9.00%) in reasonable range"),
        "{:?}",
        results.info
    );
    let _ = std::fs::remove_file(&p);

    // Outside range.
    let shared = shared_xml(&["WACC"]);
    let p = tmp("wacc-out.xlsx");
    build(
        &p,
        &["DCF"],
        vec![sheet_xml(&[c_shared("A1", 0), c_num("B1", 0.30)])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results
            .warnings
            .iter()
            .any(|m| m == "WACC (30.00%) is outside typical range (5%-20%). Verify calculation."),
        "{:?}",
        results.warnings
    );
    let _ = std::fs::remove_file(&p);

    // Missing value.
    let shared = shared_xml(&["nothing here"]);
    let p = tmp("wacc-miss.xlsx");
    build(
        &p,
        &["DCF"],
        vec![sheet_xml(&[c_shared("A1", 0)])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results
            .warnings
            .iter()
            .any(|m| m == "Could not locate WACC value"),
        "{:?}",
        results.warnings
    );
    let _ = std::fs::remove_file(&p);
}

// ORACLE: `_check_terminal_value_proportion` high/low/ok/missing arms.
#[test]
fn terminal_value_proportion_arms() {
    // 65% of EV: ok.
    let shared = shared_xml(&["Terminal Value PV", "Enterprise Value"]);
    let p = tmp("tv-ok.xlsx");
    build(
        &p,
        &["DCF"],
        vec![sheet_xml(&[
            c_shared("A1", 0),
            c_num("B1", 650.0),
            c_shared("A2", 1),
            c_num("B2", 1000.0),
        ])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results
            .info
            .iter()
            .any(|m| m == "✓ Terminal value is 65.0% of EV"),
        "{:?}",
        results.info
    );
    let _ = std::fs::remove_file(&p);

    // 85%: over-reliant.
    let shared = shared_xml(&["Terminal Value PV", "Enterprise Value"]);
    let p = tmp("tv-high.xlsx");
    build(
        &p,
        &["DCF"],
        vec![sheet_xml(&[
            c_shared("A1", 0),
            c_num("B1", 850.0),
            c_shared("A2", 1),
            c_num("B2", 1000.0),
        ])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results
            .warnings
            .iter()
            .any(|m| m.contains("Terminal value is 85.0% of EV") && m.contains("over-reliant")),
        "{:?}",
        results.warnings
    );
    let _ = std::fs::remove_file(&p);

    // 20%: conservative.
    let shared = shared_xml(&["Terminal Value PV", "Enterprise Value"]);
    let p = tmp("tv-low.xlsx");
    build(
        &p,
        &["DCF"],
        vec![sheet_xml(&[
            c_shared("A1", 0),
            c_num("B1", 200.0),
            c_shared("A2", 1),
            c_num("B2", 1000.0),
        ])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results
            .warnings
            .iter()
            .any(|m| m.contains("Terminal value is 20.0% of EV") && m.contains("too conservative")),
        "{:?}",
        results.warnings
    );
    let _ = std::fs::remove_file(&p);
}

// ORACLE: `validate_all` PASS shape + `main` ERROR shape.
#[test]
fn full_pass_model_and_json_shapes() {
    let shared = shared_xml(&[
        "Terminal Growth",
        "WACC",
        "Terminal Value PV",
        "Enterprise Value",
        "note",
    ]);
    let p = tmp("full-pass.xlsx");
    build(
        &p,
        &["DCF", "WACC", "Sensitivity"],
        vec![
            sheet_xml(&[
                c_shared("A1", 0),
                c_num("B1", 0.03),
                c_shared("A2", 1),
                c_num("B2", 0.09),
                c_shared("A3", 2),
                c_num("B3", 650.0),
                c_shared("A4", 3),
                c_num("B4", 1000.0),
                c_formula_num("C1", "B3+B4", 1650.0),
            ]),
            sheet_xml(&[c_shared("A1", 1), c_num("B1", 0.09)]),
            sheet_xml(&[c_shared("A1", 4), c_num("B1", 1.0)]),
        ],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert_eq!(results.status, "PASS");
    assert_eq!(results.error_count, 0);
    assert_eq!(results.error_count, results.errors.len());
    assert_eq!(results.warning_count, results.warnings.len());
    let v = results.to_json();
    assert_eq!(v["status"], "PASS");
    assert_eq!(v["file"], p.to_string_lossy().to_string());
    assert_eq!(v["error_count"], 0);
    assert!(v["validation_date"].as_str().is_some_and(|s| !s.is_empty()));
    let _ = std::fs::remove_file(&p);

    // Upstream `main` except-branch payload.
    let e = error_json("m.xlsx", "boom");
    assert_eq!(e["status"], "ERROR");
    assert_eq!(e["file"], "m.xlsx");
    assert_eq!(e["error"], "boom");
}

// ORACLE: missing DCF sheet warns (KeyError arm + TV/wacc fallbacks).
#[test]
fn missing_dcf_sheet_warns() {
    let shared = shared_xml(&["WACC"]);
    let p = tmp("no-dcf.xlsx");
    build(
        &p,
        &["WACC"],
        vec![sheet_xml(&[c_shared("A1", 0), c_num("B1", 0.09)])],
        Some(shared),
    );
    let results = validate_dcf_model(&p.to_string_lossy()).expect("validate");
    assert!(
        results.warnings.iter().any(|m| m == "DCF sheet not found"),
        "{:?}",
        results.warnings
    );
    assert!(
        results
            .warnings
            .iter()
            .any(|m| m == "Could not locate terminal growth and WACC values"
                || m.contains("Could not validate terminal value proportion")),
        "{:?}",
        results.warnings
    );
    let _ = std::fs::remove_file(&p);
}
