//! Parity tests for `skills/productivity/microsoft-office/scripts/xlsx_create.py`
//! @ a6d60ed.
//!
//! Upstream coverage: `skills/productivity/microsoft-office/tests/test_xlsx_skill.py`
//! (SPEC-driven create with typed values, formulas, number formats, styling,
//! dimensions, merges, freeze, autofilter, conditional formats, charts,
//! validations, recalc flag, Unicode sheets, tables, defined names,
//! hyperlinks, notes, protection). The Rust port writes OOXML directly via
//! `zip`; these oracles drive the same SPEC shapes and assert the same bytes
//! appear in the package (sheet XML, styles, workbook, drawings, charts,
//! tables, comments, protection). No executable check is run by the agent:
//! `cargo test` is deferred to CI.

use std::collections::HashSet;
use std::io::Read;

use hermes_tools::xlsx_create::{
    cell_coordinate, col_letter, column_index_from_string, create_xlsx_bytes,
    create_xlsx_from_spec_json, hash_sheet_password, normalize_formula, parse_cell, parse_typed,
    range_boundaries, split_coord, summary_json, CellValue,
};
use serde_json::{json, Value};

fn spec_value() -> Value {
    json!({
        "full_calc_on_load": true,
        "sheets": [
            {
                "name": "Data",
                "rows": [
                    [
                        {"value": "Region", "bold": true, "fill": "DDEBF7", "border": "thin", "align": "center", "valign": "center"},
                        {"value": "Sales", "bold": true, "fill": "DDEBF7"},
                        {"value": "Growth", "bold": true},
                        {"value": "Audited", "bold": true},
                        {"value": "Closed", "bold": true},
                        {"value": "Status", "bold": true},
                    ],
                    ["North", 1500.5, {"value": 0.125, "format": "0.0%"}, true,
                     {"value": "2026-01-31", "type": "date", "format": "yyyy-mm-dd"}, "Yes"],
                    ["South", 900, {"value": -0.03, "format": "0.0%"}, false,
                     {"value": "2026-02-28", "type": "date", "format": "yyyy-mm-dd"}, "No"],
                    ["East", 2100, {"value": 0.4, "format": "0.0%"}, true,
                     {"value": "2026-03-31", "type": "date", "format": "yyyy-mm-dd"}, "Yes"],
                ],
                "cells": {
                    "A6": {"value": "Total", "bold": true, "italic": true, "font_size": 12, "font_color": "1F4E78"},
                    "B6": {"formula": "SUM(B2:B4)", "format": "$#,##0.00"},
                },
                "column_widths": {"A": 18, "B": 14},
                "row_heights": {"1": 24},
                "merges": ["A8:C8"],
                "freeze_panes": "A2",
                "autofilter": "A1:F4",
                "conditional_formats": [
                    {"range": "B2:B4", "type": "cell_is", "operator": "greaterThan", "formula": ["1000"], "fill": "C6EFCE"},
                    {"range": "C2:C4", "type": "color_scale"},
                ],
                "charts": [
                    {"type": "bar", "title": "Sales by region", "anchor": "H2", "data": "B1:B4", "categories": "A2:A4"},
                    {"type": "line", "title": "Growth", "anchor": "H18", "data": "C1:C4", "categories": "A2:A4"},
                    {"type": "pie", "title": "Share", "anchor": "P2", "data": "B2:B4", "categories": "A2:A4", "titles_from_data": false},
                ],
                "validations": [
                    {"range": "F2:F10", "type": "list", "formula1": "\"Yes,No,Maybe\""},
                ],
            },
            {"name": "Notes", "rows": [["Zürich", "Фамилия", "12,5%"]]},
        ]
    })
}

fn zip_parts(bytes: &[u8]) -> std::collections::HashMap<String, String> {
    let cursor = std::io::Cursor::new(bytes.to_vec());
    let mut zf = zip::ZipArchive::new(cursor).expect("valid zip");
    let mut out = std::collections::HashMap::new();
    for i in 0..zf.len() {
        let mut f = zf.by_index(i).expect("entry");
        let name = f.name().to_string();
        let mut s = Vec::new();
        f.read_to_end(&mut s).expect("read");
        out.insert(name, String::from_utf8_lossy(&s).into_owned());
    }
    out
}

#[test]
fn column_index_matches_openpyxl() {
    assert_eq!(column_index_from_string("A").unwrap(), 1);
    assert_eq!(column_index_from_string("B").unwrap(), 2);
    assert_eq!(column_index_from_string("Z").unwrap(), 26);
    assert_eq!(column_index_from_string("AA").unwrap(), 27);
    assert_eq!(column_index_from_string("AB").unwrap(), 28);
    assert_eq!(column_index_from_string("a").unwrap(), 1);
    assert!(column_index_from_string("").is_err());
    assert!(column_index_from_string("A1").is_err());
    assert_eq!(col_letter(1), "A");
    assert_eq!(col_letter(28), "AB");
    assert_eq!(cell_coordinate(2, 6), "B6");
}

#[test]
fn split_coord_and_range_boundaries() {
    assert_eq!(split_coord("B6").unwrap(), (2, 6));
    assert_eq!(split_coord("$B$6").unwrap(), (2, 6));
    assert!(split_coord("A0").is_err());
    assert!(split_coord("").is_err());
    assert_eq!(range_boundaries("B2:B4").unwrap(), (2, 2, 4, 4));
    assert_eq!(range_boundaries("A1").unwrap(), (1, 1, 1, 1));
    assert_eq!(range_boundaries("$B$2:$B$4").unwrap(), (2, 2, 4, 4));
    assert_eq!(range_boundaries("'Data'!A1:C4").unwrap(), (1, 1, 3, 4));
    assert!(range_boundaries("bogus").is_err());
    assert!(range_boundaries("A1:Z").is_err());
}

#[test]
fn formula_normalization_adds_equals() {
    assert_eq!(normalize_formula("SUM(B2:B4)"), "=SUM(B2:B4)");
    assert_eq!(normalize_formula("=SUM(B2:B4)"), "=SUM(B2:B4)");
    let cell = parse_cell(&json!({"formula": "SUM(B2:B4)"})).unwrap();
    assert_eq!(cell.value, CellValue::Formula("=SUM(B2:B4)".to_string()));
}

#[test]
fn parse_typed_scalars_and_dates() {
    assert_eq!(
        parse_typed(&json!(true), None).unwrap(),
        CellValue::Bool(true)
    );
    assert_eq!(
        parse_typed(&json!(false), None).unwrap(),
        CellValue::Bool(false)
    );
    assert_eq!(parse_typed(&json!(null), None).unwrap(), CellValue::Empty);
    match parse_typed(&json!(1500.5), None).unwrap() {
        CellValue::Number(n) => assert!((n - 1500.5).abs() < 1e-9),
        other => panic!("number {other:?}"),
    }
    assert_eq!(
        parse_typed(&json!("hi"), None).unwrap(),
        CellValue::Text("hi".to_string())
    );
    let d = parse_typed(&json!("2026-01-31"), Some("date")).unwrap();
    assert_eq!(
        d,
        CellValue::Date(chrono::NaiveDate::from_ymd_opt(2026, 1, 31).unwrap())
    );
    assert!(parse_typed(&json!("not-a-date"), Some("date")).is_err());
    let dt = parse_typed(&json!("2026-01-31T00:00:00"), Some("datetime")).unwrap();
    match dt {
        CellValue::DateTime(_) => {}
        other => panic!("datetime {other:?}"),
    }
}

#[test]
fn parse_cell_styling_and_errors() {
    let cell = parse_cell(&json!({
        "value": "Region", "bold": true, "fill": "DDEBF7",
        "border": "thin", "align": "center", "valign": "center"
    }))
    .unwrap();
    assert!(cell.bold);
    assert_eq!(cell.fill.as_deref(), Some("FFDDEBF7"));
    assert_eq!(cell.border.as_deref(), Some("thin"));
    assert_eq!(cell.align.as_deref(), Some("center"));
    let hyp =
        parse_cell(&json!({"value": "docs", "hyperlink": "https://example.com/docs"})).unwrap();
    assert_eq!(hyp.hyperlink.as_deref(), Some("https://example.com/docs"));
    let note = parse_cell(&json!({"value": 1, "note": "quarterly rate"})).unwrap();
    let n = note.note.expect("note");
    assert_eq!(n.text, "quarterly rate");
    assert_eq!(n.author, "xlsx-skill");
    let note2 =
        parse_cell(&json!({"value": 1, "note": {"text": "check", "author": "QA"}})).unwrap();
    assert_eq!(note2.note.expect("note2").author, "QA");
    assert!(parse_cell(&json!({"value": 1, "border": "dash"})).is_err());
    assert!(parse_cell(&json!({"value": 1, "align": "justify"})).is_err());
    assert!(parse_cell(&json!({"value": 1, "format": 42})).is_err());
}

#[test]
fn password_hash_is_stable_hex() {
    let a = hash_sheet_password("your-password");
    let b = hash_sheet_password("your-password");
    assert_eq!(a, b);
    assert_eq!(a.len(), 4);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(a, a.to_uppercase());
    assert_ne!(a, hash_sheet_password("other"));
}

#[test]
fn create_features_roundtrip_matches_upstream_spec() {
    let spec = spec_value();
    let (bytes, sheets) = create_xlsx_bytes(&spec).expect("build");
    assert_eq!(sheets, vec!["Data".to_string(), "Notes".to_string()]);
    let parts = zip_parts(&bytes);
    for name in [
        "[Content_Types].xml",
        "_rels/.rels",
        "xl/workbook.xml",
        "xl/_rels/workbook.xml.rels",
        "xl/styles.xml",
        "xl/worksheets/sheet1.xml",
        "xl/worksheets/sheet2.xml",
    ] {
        assert!(parts.contains_key(name), "missing {name}");
    }
    let wb = &parts["xl/workbook.xml"];
    assert!(wb.contains("fullCalcOnLoad=\"1\""), "recalc flag");
    assert!(wb.contains("name=\"Data\"") && wb.contains("name=\"Notes\""));
    let s1 = &parts["xl/worksheets/sheet1.xml"];
    // typed values
    assert!(s1.contains("<v>1500.5</v>"), "B2 numeric");
    assert!(s1.contains("t=\"b\""), "bool type marker");
    // formula + number formats via style ids; formula text must be exact
    assert!(
        s1.contains("<f>SUM(B2:B4)</f>"),
        "B6 formula without leading = in xml"
    );
    // dimensions / merges / freeze / autofilter
    assert!(s1.contains("<mergeCell ref=\"A8:C8\"/>"));
    assert!(s1.contains("topLeftCell=\"A2\"") && s1.contains("state=\"frozen\""));
    assert!(s1.contains("<autoFilter ref=\"A1:F4\"/>"));
    // conditional formatting: two blocks, cellIs + colorScale
    assert_eq!(s1.matches("<conditionalFormatting").count(), 2);
    assert!(s1.contains("type=\"cellIs\"") && s1.contains("operator=\"greaterThan\""));
    assert!(s1.contains("<formula>1000</formula>"));
    assert!(s1.contains("type=\"colorScale\""));
    // validation
    assert!(s1.contains("<dataValidation"));
    assert!(s1.contains("sqref=\"F2:F10\""));
    assert!(s1.contains("<formula1>&quot;Yes,No,Maybe&quot;</formula1>"));
    // charts + drawing
    assert!(s1.contains("<drawing r:id=\"rIdDraw\"/>"));
    let drawing = parts.get("xl/drawings/drawing1.xml").expect("drawing");
    assert_eq!(drawing.matches("<xdr:twoCellAnchor>").count(), 3);
    let mut kinds = HashSet::new();
    for i in 0..3 {
        let key = format!("xl/charts/chart{}.xml", 0 * 100 + i + 1);
        let c = parts.get(&key).unwrap_or_else(|| panic!("missing {key}"));
        if c.contains("<c:barChart>") {
            kinds.insert("bar");
        }
        if c.contains("<c:lineChart>") {
            kinds.insert("line");
        }
        if c.contains("<c:pieChart>") {
            kinds.insert("pie");
        }
        assert!(c.contains("Sales by region") || c.contains("Growth") || c.contains("Share"));
    }
    assert_eq!(kinds, HashSet::from(["bar", "line", "pie"]));
    // column widths / row height
    assert!(s1.contains("<col min=\"1\" max=\"1\" width=\"18\""));
    assert!(s1.contains("<col min=\"2\" max=\"2\" width=\"14\""));
    assert!(s1.contains("<row r=\"1\" ht=\"24\""));
    // styles carry the upstream formats and fills
    let styles = &parts["xl/styles.xml"];
    assert!(styles.contains("0.0%"));
    assert!(styles.contains("$#,##0.00"));
    assert!(styles.contains("yyyy-mm-dd"));
    assert!(styles.contains("FFDDEBF7"));
    assert!(styles.contains("FFC6EFCE"));
    // unicode sheet survives as inlineStr
    let s2 = &parts["xl/worksheets/sheet2.xml"];
    assert!(s2.contains("Zürich"));
    assert!(s2.contains("Фамилия"));
    assert!(s2.contains("12,5%"));
    // summary shape matches upstream stdout
    let summary: Value = serde_json::from_str(&summary_json("report.xlsx", &sheets)).unwrap();
    assert_eq!(summary["ok"], json!(true));
    assert_eq!(summary["sheets"], json!(["Data", "Notes"]));
}

#[test]
fn date_serial_matches_excel_calendar() {
    // 2026-01-31 serial is days since 1899-12-31 plus the Lotus leap day.
    let spec = spec_value();
    let (bytes, _) = create_xlsx_bytes(&spec).expect("build");
    let parts = zip_parts(&bytes);
    let s1 = &parts["xl/worksheets/sheet1.xml"];
    // E2 is the first date cell (2026-01-31). Serial must be > 45000 and
    // identical for every cell with the same date + format combo.
    let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 31).unwrap();
    let target = chrono::NaiveDate::from_ymd_opt(2026, 1, 31).unwrap();
    assert!(s1.len() > 1000);
    // Exact serial for 2026-01-31 with the bug offset.
    let expected = {
        let mut d = (target - base).num_days() as f64;
        if target >= chrono::NaiveDate::from_ymd_opt(1900, 3, 1).unwrap() {
            d += 1.0;
        }
        d as i64
    };
    assert!(
        s1.contains(&format!("<v>{expected}</v>")),
        "E2 serial {expected}"
    );
}

#[test]
fn tables_defined_names_hyperlinks_notes_protection() {
    let spec = json!({
        "defined_names": {"Rate": "'D'!$B$1"},
        "sheets": [{
            "name": "D",
            "rows": [["Item", "Qty"], ["a", 1]],
            "cells": {
                "A3": {"value": "docs", "hyperlink": "https://example.com/docs"},
                "B3": {"value": 0.07, "note": "quarterly rate"},
                "C3": {"value": 1, "note": {"text": "check", "author": "QA"}},
            },
            "tables": [{"name": "Stock", "range": "A1:B2", "style": "TableStyleLight1"}],
            "protection": {"password": "your-password", "unlock": ["B1:B2"]},
        }],
    });
    let (bytes, sheets) = create_xlsx_bytes(&spec).expect("build");
    assert_eq!(sheets, vec!["D".to_string()]);
    let parts = zip_parts(&bytes);
    let wb = &parts["xl/workbook.xml"];
    assert!(wb.contains("<definedName name=\"Rate\">'D'!$B$1</definedName>"));
    let sheet = &parts["xl/worksheets/sheet1.xml"];
    assert!(sheet.contains("<tablePart r:id=\"rIdTab1\"/>"));
    assert!(sheet.contains("<hyperlinks>") && sheet.contains("rIdHyp100"));
    assert!(sheet.contains("<sheetProtection password=\""));
    assert!(sheet.contains("sheet=\"1\""));
    let table = parts.get("xl/tables/table1.xml").expect("table");
    assert!(table.contains("name=\"Stock\"") && table.contains("ref=\"A1:B2\""));
    assert!(table.contains("TableStyleLight1"));
    let comments = parts.get("xl/comments1.xml").expect("comments");
    assert!(comments.contains("quarterly rate"));
    assert!(comments.contains("QA"));
    assert!(parts.contains_key("xl/drawings/vmlDrawing1.vml"));
    let rels = parts
        .get("xl/worksheets/_rels/sheet1.xml.rels")
        .expect("sheet rels");
    assert!(rels.contains("Target=\"https://example.com/docs\""));
    assert!(rels.contains("TargetMode=\"External\""));
    // unlocked cells carry an xf with locked=0 in styles
    let styles = &parts["xl/styles.xml"];
    assert!(
        styles.contains("locked=\"0\""),
        "unlock maps to xf protection"
    );
}

#[test]
fn invalid_specs_fail_closed() {
    // unknown chart type (upstream KeyError) is a typed error here.
    let bad_chart =
        json!({"sheets": [{"name": "S", "charts": [{"type": "nope", "data": "A1:A2"}]}]});
    assert!(create_xlsx_bytes(&bad_chart).is_err());
    // validation without formula1 (upstream KeyError) errors.
    let bad_dv = json!({"sheets": [{"name": "S", "validations": [{"range": "A1:A2"}]}]});
    assert!(create_xlsx_bytes(&bad_dv).is_err());
    // table without name/range errors.
    let bad_table = json!({"sheets": [{"name": "S", "tables": [{"name": "T"}]}]});
    assert!(create_xlsx_bytes(&bad_table).is_err());
    // bad merge range errors.
    let bad_merge = json!({"sheets": [{"name": "S", "merges": ["bogus"]}]});
    assert!(create_xlsx_bytes(&bad_merge).is_err());
    // bad column width key errors.
    let bad_col = json!({"sheets": [{"name": "S", "column_widths": {"ZZZ9": 10}}]});
    assert!(create_xlsx_bytes(&bad_col).is_err());
    // unknown conditional type errors.
    let bad_cf = json!({"sheets": [{"name": "S", "conditional_formats": [{"range": "A1:A2", "type": "nope"}]}]});
    assert!(create_xlsx_bytes(&bad_cf).is_err());
}

#[test]
fn file_write_and_empty_workbook() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("report.xlsx");
    let spec = spec_value().to_string();
    let sheets = create_xlsx_from_spec_json(&spec, &out).expect("write");
    assert_eq!(sheets, vec!["Data".to_string(), "Notes".to_string()]);
    let bytes = std::fs::read(&out).expect("read back");
    assert!(bytes.starts_with(b"PK"), "zip signature");
    // Empty spec yields zero sheets but still a valid package.
    let (empty_bytes, empty_sheets) = create_xlsx_bytes(&json!({"sheets": []})).expect("empty");
    assert!(empty_sheets.is_empty());
    let parts = zip_parts(&empty_bytes);
    assert!(parts["xl/workbook.xml"].contains("<sheets></sheets>"));
}
