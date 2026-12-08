//! Parity oracles for
//! `skills/productivity/microsoft-office/scripts/xlsx_to_csv.py` @ a6d60ed.
//!
//! Mirrors the CSV-relevant oracles in upstream
//! `skills/productivity/microsoft-office/tests/test_xlsx_skill.py`
//! (`test_csv_roundtrip_nonascii`, `test_help_and_errors`): unicode
//! round-trip, bool/date rendering, `--sheet`, `--encoding utf-8-sig`,
//! and failure JSON. Formula `data_only` behavior mirrors the script's
//! `load_workbook(data_only=...)` contract directly.
//! Tier: `unit`.

use std::io::Write;

use hermes_tools::xlsx_to_csv::{
    error_json, export_bytes, export_file, parse_encoding, render_csv, success_json,
    CsvEncoding, XlsxToCsvError, XlsxToCsvOptions,
};

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn tmp(name: &str) -> std::path::PathBuf {
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("xtc_{n}_{name}"))
}

fn zip_xlsx(
    workbook: &str,
    rels: &str,
    shared: Option<&str>,
    styles: Option<&str>,
    sheets: &[(&str, &str)],
) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zf = zip::ZipWriter::new(&mut buf);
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
        if let Some(s) = styles {
            zf.start_file("xl/styles.xml", opts).unwrap();
            zf.write_all(s.as_bytes()).unwrap();
        }
        for (part, xml) in sheets {
            zf.start_file(part, opts).unwrap();
            zf.write_all(xml.as_bytes()).unwrap();
        }
        zf.finish().unwrap();
    }
    buf.into_inner()
}

fn import_book() -> Vec<u8> {
    // Upstream round-trip shape: unicode strings, bool, date, int.
    let workbook = format!(
        r#"<workbook xmlns="{NS_S}" xmlns:r="{NS_R}"><sheets><sheet name="Import" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="worksheets/sheet1.xml" Type="x"/></Relationships>"#;
    let shared = format!(
        r#"<sst xmlns="{NS_S}"><si><t>City</t></si><si><t>Zürich</t></si><si><t>Фамилия</t></si><si><t>12,5%</t></si></sst>"#
    );
    // Row 2: shared-string city/surname, decimal-comma string stays raw,
    // bool TRUE, date serial 44927 (2023-01-01) with a date style.
    let styles = format!(
        r#"<styleSheet xmlns="{NS_S}"><numFmts count="1"><numFmt numFmtId="165" formatCode="yyyy-mm-dd"/></numFmts><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="165"/></cellXfs></styleSheet>"#
    );
    let sheet = format!(
        r#"<worksheet xmlns="{NS_S}"><sheetData>"#
        r#"<row r="1"><c r="A1" t="s"><v>0</v></c></row>"#
        r#"<row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2" t="s"><v>3</v></c><c r="C2" t="s"><v>2</v></c><c r="D2" t="b"><v>1</v></c><c r="E2" s="1"><v>44927</v></c></row>"#
        r#"<row r="3"><c r="A3"><v>7</v></c><c r="B3"><v>1500.5</v></c><c r="C3" t="b"><v>0</v></c></row>"#
        r#"</sheetData></worksheet>"#
    );
    zip_xlsx(
        &workbook,
        rels,
        Some(&shared),
        Some(&styles),
        &[("xl/worksheets/sheet1.xml", &sheet)],
    )
}

fn csv_rows(report_csv: &[u8]) -> Vec<Vec<String>> {
    let text = std::str::from_utf8(report_csv).expect("utf-8 csv");
    // Minimal split matching the renderer's \r\n dialect (no quoted
    // newlines in these fixtures).
    text.split("\r\n")
        .filter(|l| !l.is_empty())
        .map(|l| l.split(',').map(str::to_string).collect())
        .collect()
}

#[test]
fn roundtrip_nonascii_bool_and_date() {
    // Upstream test_csv_roundtrip_nonascii rows[1] shape.
    let data = import_book();
    let report = export_bytes(&data, &XlsxToCsvOptions::default()).expect("export");
    assert_eq!(report.sheet, "Import");
    assert_eq!(report.rows, 3);
    let rows = csv_rows(&report.csv);
    assert_eq!(rows[1][0], "Zürich");
    assert_eq!(rows[1][1], "12,5%");
    assert_eq!(rows[1][2], "Фамилия");
    assert_eq!(rows[1][3], "True");
    assert_eq!(rows[1][4], "2023-01-01");
    assert_eq!(rows[2][0], "7");
    assert_eq!(rows[2][1], "1500.5");
    assert_eq!(rows[2][2], "False");
}

#[test]
fn utf8_sig_prefixes_bom() {
    let data = import_book();
    let opts = XlsxToCsvOptions {
        encoding: CsvEncoding::Utf8Sig,
        ..Default::default()
    };
    let report = export_bytes(&data, &opts).expect("export");
    assert!(report.csv.starts_with(b"\xef\xbb\xbf"));
    let plain = export_bytes(&data, &XlsxToCsvOptions::default()).expect("export");
    assert!(!plain.csv.starts_with(b"\xef\xbb\xbf"));
}

#[test]
fn explicit_sheet_and_missing_sheet() {
    let workbook = format!(
        r#"<workbook xmlns="{NS_S}" xmlns:r="{NS_R}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Notes" sheetId="2" r:id="rId2"/></sheets></workbook>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="worksheets/sheet1.xml" Type="x"/><Relationship Id="rId2" Target="worksheets/sheet2.xml" Type="x"/></Relationships>"#;
    let sheet1 = format!(
        r#"<worksheet xmlns="{NS_S}"><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData></worksheet>"#
    );
    let sheet2 = format!(
        r#"<worksheet xmlns="{NS_S}"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Zürich</t></is></c></row></sheetData></worksheet>"#
    );
    let data = zip_xlsx(
        &workbook,
        rels,
        None,
        None,
        &[
            ("xl/worksheets/sheet1.xml", &sheet1),
            ("xl/worksheets/sheet2.xml", &sheet2),
        ],
    );
    let opts = XlsxToCsvOptions {
        sheet: Some("Notes".to_string()),
        ..Default::default()
    };
    let report = export_bytes(&data, &opts).expect("export");
    assert_eq!(report.sheet, "Notes");
    assert!(std::str::from_utf8(&report.csv).unwrap().contains("Zürich"));

    let missing = XlsxToCsvOptions {
        sheet: Some("Absent".to_string()),
        ..Default::default()
    };
    let err = export_bytes(&data, &missing).expect_err("missing sheet");
    assert_eq!(err, XlsxToCsvError::SheetNotFound("Absent".to_string()));
    // Default selects the first sheet (no activeTab recorded).
    let first = export_bytes(&data, &XlsxToCsvOptions::default()).expect("export");
    assert_eq!(first.sheet, "Data");
}

#[test]
fn active_tab_selects_default_sheet() {
    let workbook = format!(
        r#"<workbook xmlns="{NS_S}" xmlns:r="{NS_R}"><bookViews><workbookView activeTab="1"/></bookViews><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Notes" sheetId="2" r:id="rId2"/></sheets></workbook>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="worksheets/sheet1.xml" Type="x"/><Relationship Id="rId2" Target="worksheets/sheet2.xml" Type="x"/></Relationships>"#;
    let sheet1 = format!(
        r#"<worksheet xmlns="{NS_S}"><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData></worksheet>"#
    );
    let sheet2 = format!(
        r#"<worksheet xmlns="{NS_S}"><sheetData><row r="1"><c r="A1"><v>2</v></c></row></sheetData></worksheet>"#
    );
    let data = zip_xlsx(
        &workbook,
        rels,
        None,
        None,
        &[
            ("xl/worksheets/sheet1.xml", &sheet1),
            ("xl/worksheets/sheet2.xml", &sheet2),
        ],
    );
    let report = export_bytes(&data, &XlsxToCsvOptions::default()).expect("export");
    assert_eq!(report.sheet, "Notes");
}

#[test]
fn formula_string_vs_cached_value() {
    let workbook = format!(
        r#"<workbook xmlns="{NS_S}" xmlns:r="{NS_R}"><sheets><sheet name="Calc" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="worksheets/sheet1.xml" Type="x"/></Relationships>"#;
    let sheet = format!(
        r#"<worksheet xmlns="{NS_S}"><sheetData>"#
        r#"<row r="1"><c r="A1"><f>SUM(B1:B2)</f><v>5</v></c></row>"#
        r#"<row r="2"><c r="A2"><f>SUM(C1:C2)</f></c></row>"#
        r#"</sheetData></worksheet>"#
    );
    let data = zip_xlsx(
        &workbook,
        rels,
        None,
        None,
        &[("xl/worksheets/sheet1.xml", &sheet)],
    );
    let plain = export_bytes(&data, &XlsxToCsvOptions::default()).expect("export");
    let text = std::str::from_utf8(&plain.csv).unwrap();
    assert!(text.contains("=SUM(B1:B2)"), "{text}");
    assert!(text.contains("=SUM(C1:C2)"), "{text}");

    let cached = export_bytes(
        &data,
        &XlsxToCsvOptions {
            data_only: true,
            ..Default::default()
        },
    )
    .expect("export");
    let rows = csv_rows(&cached.csv);
    assert_eq!(rows[0][0], "5");
    assert_eq!(rows[1][0], "");
}

#[test]
fn delimiter_and_quoting() {
    let rows = vec![
        vec!["a;b".to_string(), "q\"q".to_string()],
        vec!["plain".to_string(), "multi\nline".to_string()],
    ];
    let out = render_csv(&rows, ';');
    assert_eq!(out, "\"a;b\";\"q\"\"q\"\r\nplain;\"multi\nline\"\r\n");
    let comma = render_csv(&[vec!["7".to_string()]], ',');
    assert_eq!(comma, "7\r\n");
    assert!(XlsxToCsvOptions::parse_delimiter(";").is_ok());
    assert!(XlsxToCsvOptions::parse_delimiter(";;").is_err());
    assert!(XlsxToCsvOptions::parse_delimiter("").is_err());
}

#[test]
fn serial_midnight_is_bare_date() {
    // 44927.5 = 2023-01-01 noon: keeps the time half.
    let workbook = format!(
        r#"<workbook xmlns="{NS_S}" xmlns:r="{NS_R}"><sheets><sheet name="D" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="worksheets/sheet1.xml" Type="x"/></Relationships>"#;
    let styles = format!(
        r#"<styleSheet xmlns="{NS_S}"><cellXfs count="1"><xf numFmtId="22"/></cellXfs></styleSheet>"#
    );
    let sheet = format!(
        r#"<worksheet xmlns="{NS_S}"><sheetData>"#
        r#"<row r="1"><c r="A1" s="0"><v>44927.5</v></c><c r="B1"><v>44927.5</v></c></row>"#
        r#"</sheetData></worksheet>"#
    );
    let data = zip_xlsx(
        &workbook,
        rels,
        None,
        Some(&styles),
        &[("xl/worksheets/sheet1.xml", &sheet)],
    );
    let report = export_bytes(&data, &XlsxToCsvOptions::default()).expect("export");
    let rows = csv_rows(&report.csv);
    // Builtin id 22 (m/d/yy h:mm) is a date format: noon serial keeps time.
    assert_eq!(rows[0][0], "2023-01-01T12:00:00");
    // Same serial without a date style stays raw.
    assert_eq!(rows[0][1], "44927.5");
}

#[test]
fn bad_inputs_are_typed() {
    let err = export_bytes(b"nope", &XlsxToCsvOptions::default()).expect_err("not a zip");
    assert!(matches!(err, XlsxToCsvError::NotXlsx(_)));
    assert!(parse_encoding("utf-8").is_ok());
    assert!(parse_encoding("UTF-8-SIG").is_ok());
    assert!(parse_encoding("latin-1").is_err());
}

#[test]
fn status_json_shapes() {
    let ok: serde_json::Value =
        serde_json::from_str(&success_json("out.csv", "Import", 3)).unwrap();
    assert_eq!(ok, serde_json::json!({"ok": true, "output": "out.csv", "sheet": "Import", "rows": 3}));
    let bad: serde_json::Value =
        serde_json::from_str(&error_json(&XlsxToCsvError::SheetNotFound("X".to_string()))).unwrap();
    assert_eq!(bad["ok"], false);
    assert!(bad["error"].as_str().unwrap().contains('X'));
}

#[test]
fn file_roundtrip_writes_csv() {
    let data = import_book();
    let input = tmp("book.xlsx");
    let output = tmp("out.csv");
    std::fs::write(&input, &data).expect("write xlsx");
    let report = export_file(&input, &output, &XlsxToCsvOptions::default()).expect("export");
    assert_eq!(report.sheet, "Import");
    let back = std::fs::read(&output).expect("read csv");
    assert_eq!(back, report.csv);
    assert!(std::str::from_utf8(&back).unwrap().contains("Zürich"));
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&output);
}
