//! Parity oracles for skills/productivity/microsoft-office/scripts/xlsx_read.py
//! @ a6d60ed (160 LOC).
//!
//! Each test mirrors an upstream mode or edge: `--sheets` inventory,
//! `--json`/`--csv` dumps (default vs named sheet, `--data-only`),
//! `--formulas`, `--notes`, `--names`, `--out` files, and the top-level
//! error arm (`{"ok": false, ...}`, exit 1). Fixtures are minimal hand-built
//! `.xlsx` zips exercising shared strings, inline strings, bools, error
//! cells, styled dates, formulas with cached values, merged cells, freeze
//! panes, autofilter, tables, protection, charts, comments, and defined
//! names.
//!
//! DEFERRED (no openpyxl oracle in this repo): byte-for-byte comparison
//! against `xlsx_read.py` output. Assertions pin the upstream-documented
//! shapes (keys, `=FORMULA` strings, `True`/`False` CSV spellings, `\r\n`
//! terminators) directly.

use std::io::Write;
use std::path::PathBuf;

use hermes_tools::xlsx_read;
use serde_json::Value;

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn tmp(name: &str) -> PathBuf {
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("xread_{n}_{name}"))
}

fn write_zip(path: &PathBuf, parts: &[(&str, &str)]) {
    let file = std::fs::File::create(path).expect("create");
    let mut zf = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in parts {
        zf.start_file(*name, opts).unwrap();
        zf.write_all(body.as_bytes()).unwrap();
    }
    zf.finish().unwrap();
}

fn workbook(active_tab: u32, sheets: &str, names: &str) -> String {
    format!(
        r#"<workbook xmlns="{NS_S}" xmlns:r="{NS_R}"><bookViews><workbookView activeTab="{active_tab}"/></bookViews><sheets>{sheets}</sheets>{names}</workbook>"#
    )
}

fn wb_rels() -> String {
    format!(
        r#"<Relationships xmlns="{NS_PKG}"><Relationship Id="rId1" Type="t" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="t" Target="worksheets/sheet2.xml"/></Relationships>"#
    )
}

fn sheet1_rels() -> String {
    format!(
        r#"<Relationships xmlns="{NS_PKG}"><Relationship Id="rIdC1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments/comment1.xml"/><Relationship Id="rIdT1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/><Relationship Id="rIdCh1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart1.xml"/></Relationships>"#
    )
}

fn build_main(path: &PathBuf) {
    let sheets = format!(
        r#"<sheet name="Data" sheetId="1" xmlns:r="{NS_R}" r:id="rId1"/>"#
            + &format!(r#"<sheet name="Second" sheetId="2" xmlns:r="{NS_R}" r:id="rId2"/>"#)
    );
    let names = r#"<definedNames><definedName name="MyRange">Data!$A$1:$B$2</definedName></definedNames>"#;
    let shared = format!(
        r#"<sst xmlns="{NS_S}" count="5" uniqueCount="5"><si><t>Name</t></si><si><t>Score</t></si><si><t>Alice</t></si><si><t>say "hi"</t></si><si><t>merged</t></si></sst>"#
    );
    let styles = format!(
        r#"<styleSheet xmlns="{NS_S}"><numFmts count="0"/><cellXfs count="3"><xf numFmtId="0" applyNumberFormat="1"/><xf numFmtId="14" applyNumberFormat="1"/><xf numFmtId="22" applyNumberFormat="1"/></cellXfs></styleSheet>"#
    );
    let sheet1 = format!(
        r#"<worksheet xmlns="{NS_S}" xmlns:r="{NS_R}"><dimension ref="A1:E4"/><sheetViews><sheetView><pane xSplit="1" ySplit="1" topLeftCell="B2" activePane="bottomRight" state="frozen"/></sheetView></sheetViews><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="b"><v>1</v></c><c r="D1" s="1"><v>44927</v></c><c r="E1"><v>2.5</v></c></row><row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2"><v>95</v></c><c r="C2" t="inlineStr"><is><t>hi, there</t></is></c><c r="D2" s="2"><v>44927.5</v></c></row><row r="3"><c r="A3"><f>SUM(B1:B2)</f><v>190</v></c><c r="B3" t="e"><v>#DIV/0!</v></c><c r="C3" t="s"><v>3</v></c></row><row r="4"><c r="A4" t="s"><v>4</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A4:B4"/></mergeCells><autoFilter ref="A1:B2"/><tableParts count="1"><tablePart r:id="rIdT1"/></tableParts><sheetProtection sheet="1"/></worksheet>"#
    );
    let sheet2 = format!(
        r#"<worksheet xmlns="{NS_S}"><sheetData><row r="1"><c r="A1" t="str"><v>second</v></c></row></sheetData></worksheet>"#
    );
    let comments = format!(
        r#"<comments xmlns="{NS_S}"><authors><author>Ada</author></authors><commentList><comment ref="B2" authorId="0"><text><t>check score</t></text></comment></commentList></comments>"#
    );
    let table = format!(
        r#"<table xmlns="{NS_S}" id="1" name="Table1" displayName="Table1" ref="A1:B2"/>"#
    );
    write_zip(
        path,
        &[
            ("xl/workbook.xml", &workbook(1, &sheets, names)),
            ("xl/_rels/workbook.xml.rels", &wb_rels()),
            ("xl/sharedStrings.xml", &shared),
            ("xl/styles.xml", &styles),
            ("xl/worksheets/sheet1.xml", &sheet1),
            ("xl/worksheets/sheet2.xml", &sheet2),
            ("xl/worksheets/_rels/sheet1.xml.rels", &sheet1_rels()),
            ("xl/comments/comment1.xml", &comments),
            ("xl/tables/table1.xml", &table),
        ],
    );
}

fn build_empty(path: &PathBuf) {
    let sheets = format!(r#"<sheet name="Blank" sheetId="1" xmlns:r="{NS_R}" r:id="rId1"/>"#);
    let sheet = format!(r#"<worksheet xmlns="{NS_S}"><sheetData/></worksheet>"#);
    let rels = format!(
        r#"<Relationships xmlns="{NS_PKG}"><Relationship Id="rId1" Type="t" Target="worksheets/sheet1.xml"/></Relationships>"#
    );
    write_zip(
        path,
        &[
            ("xl/workbook.xml", &workbook(0, &sheets, "")),
            ("xl/_rels/workbook.xml.rels", &rels),
            ("xl/worksheets/sheet1.xml", &sheet),
        ],
    );
}

#[test]
fn sheets_inventory() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    let v = xlsx_read::sheets_info(&p.to_string_lossy()).expect("sheets");
    assert_eq!(v["sheets"].as_array().unwrap().len(), 2);
    let data = &v["sheets"][0];
    assert_eq!(data["name"], Value::String("Data".to_string()));
    assert_eq!(data["dimensions"], Value::String("A1:E4".to_string()));
    assert_eq!(data["max_row"], Value::Number(4.into()));
    assert_eq!(data["max_col"], Value::Number(5.into()));
    assert_eq!(data["merged"], serde_json::json!(["A4:B4"]));
    assert_eq!(data["charts"], Value::Number(1.into()));
    assert_eq!(data["freeze_panes"], Value::String("B2".to_string()));
    assert_eq!(data["autofilter"], Value::String("A1:B2".to_string()));
    assert_eq!(data["tables"], serde_json::json!({"Table1": "A1:B2"}));
    assert_eq!(data["protected"], Value::Bool(true));
    let second = &v["sheets"][1];
    assert_eq!(second["name"], Value::String("Second".to_string()));
    assert_eq!(second["protected"], Value::Bool(false));
    assert_eq!(second["charts"], Value::Number(0.into()));
    assert_eq!(second["freeze_panes"], Value::Null);
    assert_eq!(v["defined_names"], serde_json::json!({"MyRange": "Data!$A$1:$B$2"}));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn json_dump_default_is_active_sheet() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    // activeTab=1 → "Second".
    let v = xlsx_read::sheet_rows_json(&p.to_string_lossy(), None, false).expect("json");
    assert_eq!(v["sheet"], Value::String("Second".to_string()));
    assert_eq!(v["rows"], serde_json::json!([["second"]]));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn json_dump_typed_cells() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    let v = xlsx_read::sheet_rows_json(&p.to_string_lossy(), Some("Data"), false).expect("json");
    assert_eq!(
        v["rows"],
        serde_json::json!([
            ["Name", "Score", true, "2023-01-01", 2.5],
            ["Alice", 95, "hi, there", "2023-01-01T12:00:00", null],
            ["=SUM(B1:B2)", "#DIV/0!", "say \"hi\"", null, null],
            ["merged", null, null, null, null],
        ])
    );
    let _ = std::fs::remove_file(&p);
}

#[test]
fn json_data_only_returns_cached_values() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    let v = xlsx_read::sheet_rows_json(&p.to_string_lossy(), Some("Data"), true).expect("json");
    assert_eq!(v["rows"][2][0], Value::Number(190.into()));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn csv_dump_exact_text() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    let text = xlsx_read::sheet_rows_csv(&p.to_string_lossy(), Some("Data"), false).expect("csv");
    assert_eq!(
        text,
        "Name,Score,True,2023-01-01,2.5\r\n\
         Alice,95,\"hi, there\",2023-01-01T12:00:00,\r\n\
         =SUM(B1:B2),#DIV/0!,\"say \"\"hi\"\"\",,\r\n\
         merged,,,,\r\n"
    );
    let _ = std::fs::remove_file(&p);
}

#[test]
fn csv_out_file_returns_ok_shape() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    let out = tmp("data.csv");
    let v = xlsx_read::write_sheet_csv(
        &p.to_string_lossy(),
        Some("Data"),
        false,
        &out.to_string_lossy(),
        "utf-8",
    )
    .expect("out");
    assert_eq!(v["ok"], Value::Bool(true));
    assert_eq!(v["out"], Value::String(out.to_string_lossy().to_string()));
    assert_eq!(v["rows"], Value::Number(4.into()));
    let written = std::fs::read_to_string(&out).expect("read out");
    assert_eq!(
        written,
        xlsx_read::sheet_rows_csv(&p.to_string_lossy(), Some("Data"), false).expect("csv")
    );
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_file(&out);
}

#[test]
fn csv_out_rejects_unknown_encoding() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    let out = tmp("data.csv");
    let err = xlsx_read::write_sheet_csv(
        &p.to_string_lossy(),
        Some("Data"),
        false,
        &out.to_string_lossy(),
        "cp424",
    )
    .expect_err("encoding");
    assert!(err.0.contains("Unsupported encoding"), "{err}");
    let _ = std::fs::remove_file(&p);
}

#[test]
fn formulas_list_with_cached() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    let v = xlsx_read::formulas(&p.to_string_lossy(), None).expect("formulas");
    assert_eq!(
        v["formulas"],
        serde_json::json!([{
            "sheet": "Data",
            "cell": "A3",
            "formula": "=SUM(B1:B2)",
            "cached": 190,
        }])
    );
    let v = xlsx_read::formulas(&p.to_string_lossy(), Some("Second")).expect("filtered");
    assert_eq!(v["formulas"], Value::Array(vec![]));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn notes_list_with_author() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    let v = xlsx_read::notes(&p.to_string_lossy(), None).expect("notes");
    assert_eq!(
        v["notes"],
        serde_json::json!([{
            "sheet": "Data",
            "cell": "B2",
            "text": "check score",
            "author": "Ada",
        }])
    );
    let v = xlsx_read::notes(&p.to_string_lossy(), Some("Second")).expect("filtered");
    assert_eq!(v["notes"], Value::Array(vec![]));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn defined_names_map() {
    let p = tmp("wb.xlsx");
    build_main(&p);
    let v = xlsx_read::defined_names(&p.to_string_lossy()).expect("names");
    assert_eq!(v["defined_names"], serde_json::json!({"MyRange": "Data!$A$1:$B$2"}));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn empty_sheet_fallbacks() {
    let p = tmp("blank.xlsx");
    build_empty(&p);
    let v = xlsx_read::sheets_info(&p.to_string_lossy()).expect("sheets");
    assert_eq!(v["sheets"][0]["dimensions"], Value::String("A1:A1".to_string()));
    assert_eq!(v["sheets"][0]["max_row"], Value::Number(1.into()));
    assert_eq!(v["sheets"][0]["protected"], Value::Bool(false));
    let v = xlsx_read::sheet_rows_json(&p.to_string_lossy(), None, false).expect("json");
    assert_eq!(v["rows"], serde_json::json!([[null]]));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn error_arms() {
    let missing = tmp("nope.xlsx");
    let err = xlsx_read::sheets_info(&missing.to_string_lossy()).expect_err("missing");
    assert!(!err.0.is_empty(), "io error surfaces");
    let bad = tmp("bad.xlsx");
    std::fs::write(&bad, b"nope").expect("write");
    let err = xlsx_read::sheets_info(&bad.to_string_lossy()).expect_err("bad zip");
    assert!(err.0.contains("Not a valid XLSX"), "{err}");
    let p = tmp("wb.xlsx");
    build_main(&p);
    let err = xlsx_read::sheet_rows_json(&p.to_string_lossy(), Some("Ghost"), false)
        .expect_err("sheet");
    assert!(err.0.contains("does not exist"), "{err}");
    let _ = std::fs::remove_file(&bad);
    let _ = std::fs::remove_file(&p);
}
