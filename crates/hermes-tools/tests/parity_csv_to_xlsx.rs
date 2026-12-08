//! Parity oracles for
//! `skills/productivity/microsoft-office/scripts/csv_to_xlsx.py` @ a6d60ed.
//!
//! Mirrors the CSV-relevant oracles in upstream
//! `skills/productivity/microsoft-office/tests/test_xlsx_skill.py`
//! (`test_csv_roundtrip_nonascii`): unicode round-trip, bool/date/int
//! inference, header-stays-string, styled header/freeze/autofilter, and
//! `--encoding utf-8-sig` behavior. The workbook assertions read the
//! generated OOXML back with `zip` + `roxmltree`, so they hold without
//! `openpyxl`.
//! Tier: `unit`.

use std::io::Read;

use hermes_tools::csv_to_xlsx::{
    build_workbook, column_widths, convert_bytes, convert_file, date_to_serial,
    datetime_to_serial, decode_csv_bytes, error_json, infer, parse_csv, parse_encoding,
    python_float_text, success_json, validate_sheet_name, CellValue, CsvEncoding, CsvToXlsxError,
    CsvToXlsxOptions,
};

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

fn tmp(name: &str) -> std::path::PathBuf {
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::AtomicU64::Relaxed);
    std::env::temp_dir().join(format!("ctx_{n}_{name}"))
}

fn part(xlsx: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(xlsx)).expect("zip");
    let mut f = zip.by_name(name).expect("part");
    let mut s = String::new();
    f.read_to_string(&mut s).expect("read");
    s
}

/// Find one `<c r="REF">` cell: (type, style, value text or inline text).
fn cell(shape: &str, want: &str) -> Option<(Option<String>, Option<String>, String)> {
    let doc = roxmltree::Document::parse(shape).expect("sheet xml");
    let node = doc.descendants().find(|n| {
        n.is_element()
            && n.tag_name().namespace() == Some(NS_S)
            && n.tag_name().name() == "c"
            && n.attribute("r") == Some(want)
    })?;
    let typ = node.attribute("t").map(str::to_string);
    let style = node.attribute("s").map(str::to_string);
    if typ.as_deref() == Some("inlineStr") {
        let text = node
            .descendants()
            .filter(|n| {
                n.is_element()
                    && n.tag_name().namespace() == Some(NS_S)
                    && n.tag_name().name() == "t"
            })
            .filter_map(|t| t.text())
            .collect::<String>();
        Some((typ, style, text))
    } else {
        let text = node
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "v")
            .and_then(|v| v.text())
            .unwrap_or("")
            .to_string();
        Some((typ, style, text))
    }
}

#[test]
fn infer_matches_upstream_cast_order() {
    assert_eq!(infer(""), CellValue::Empty);
    assert_eq!(infer("true"), CellValue::Bool(true));
    assert_eq!(infer("TRUE"), CellValue::Bool(true));
    assert_eq!(infer("False"), CellValue::Bool(false));
    assert_eq!(infer("7"), CellValue::Int(7));
    assert_eq!(infer("-12"), CellValue::Int(-12));
    assert_eq!(infer("  42  "), CellValue::Int(42));
    assert_eq!(infer("1500.5"), CellValue::Float(1500.5));
    // Decimal commas, percents, and names stay strings.
    assert_eq!(infer("12,5%"), CellValue::Text("12,5%".to_string()));
    assert_eq!(infer("Фамилия"), CellValue::Text("Фамилия".to_string()));
    assert_eq!(infer("nan"), CellValue::Text("nan".to_string()));
    // ISO date and datetimes infer; offsets stay strings.
    let date = infer("2026-05-01");
    assert!(matches!(date, CellValue::Date(_)));
    assert!(matches!(infer("2026-05-01T12:30:00"), CellValue::DateTime(_)));
    assert!(matches!(infer("2026-05-01 12:30:00"), CellValue::DateTime(_)));
    assert_eq!(
        infer("2026-05-01T12:30:00+02:00"),
        CellValue::Text("2026-05-01T12:30:00+02:00".to_string())
    );
    assert_eq!(infer("North"), CellValue::Text("North".to_string()));
    assert_eq!(python_float_text(7.0), "7.0");
    assert_eq!(python_float_text(1500.5), "1500.5");
}

#[test]
fn parse_csv_quoting_and_delimiters() {
    let rows = parse_csv("a,b,c\n1,\"x,y\",\"q\"\"q\"\n", ',').expect("parse");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1], vec!["1", "x,y", "q\"q"]);
    // Blank lines yield empty rows like csv.reader.
    let rows = parse_csv("a\n\nb\n", ',').expect("parse");
    assert_eq!(rows, vec![vec!["a"], Vec::<String>::new(), vec!["b"]]);
    // Semicolon delimiter and quoted newline stay in one field.
    let rows = parse_csv("a;b\n\"x\ny\";2\n", ';').expect("parse");
    assert_eq!(rows[1], vec!["x\ny", "2"]);
    assert!(parse_csv("\"abc", ',').is_err());
    assert!(CsvToXlsxOptions::parse_delimiter(";").is_ok());
    assert!(CsvToXlsxOptions::parse_delimiter(";;").is_err());
    assert!(CsvToXlsxOptions::parse_delimiter("").is_err());
}

#[test]
fn encodings_decode_and_reject() {
    assert_eq!(parse_encoding("utf-8").expect("enc"), CsvEncoding::Utf8);
    assert_eq!(parse_encoding("utf-8-sig").expect("enc"), CsvEncoding::Utf8Sig);
    assert_eq!(parse_encoding("cp1252").expect("enc"), CsvEncoding::Cp1252);
    assert!(parse_encoding("utf-16").is_err());
    // BOM strips under utf-8-sig.
    let text = decode_csv_bytes(b"\xef\xbb\xbfA,B\n", CsvEncoding::Utf8Sig).expect("bom");
    assert_eq!(text, "A,B\n");
    // cp1252 maps 0xE9 to e-acute; undefined 0x81 fails.
    let text = decode_csv_bytes(b"caf\xe9", CsvEncoding::Cp1252).expect("cp1252");
    assert_eq!(text, "caf\u{e9}");
    assert!(decode_csv_bytes(b"\x81", CsvEncoding::Cp1252).is_err());
    assert!(decode_csv_bytes(b"\xff\xfe", CsvEncoding::Utf8).is_err());
    let text = decode_csv_bytes(b"\xff", CsvEncoding::Latin1).expect("latin1");
    assert_eq!(text, "\u{ff}");
}

#[test]
fn invalid_sheet_names_rejected() {
    assert!(validate_sheet_name("Sheet1").is_ok());
    assert!(validate_sheet_name("").is_err());
    assert!(validate_sheet_name(&"a".repeat(32)).is_err());
    for bad in ["a:b", "a/b", "a?b", "a*b", "a[b", "a]b"] {
        assert!(validate_sheet_name(bad).is_err(), "{bad}");
    }
    let opts = CsvToXlsxOptions {
        sheet_name: "a:b".to_string(),
        ..Default::default()
    };
    assert!(build_workbook(&[vec!["h".to_string()]], &opts).is_err());
}

#[test]
fn header_never_inferred_and_no_infer_mode() {
    let rows = vec![
        vec!["7".to_string(), "true".to_string(), "2026-05-01".to_string()],
        vec!["7".to_string(), "true".to_string(), "2026-05-01".to_string()],
    ];
    let xlsx = build_workbook(&rows, &CsvToXlsxOptions::default()).expect("build");
    let shape = part(&xlsx, "xl/worksheets/sheet1.xml");
    // Header stays inline strings even when numeric-looking.
    let (typ, style, text) = cell(&shape, "A1").expect("A1");
    assert_eq!(typ.as_deref(), Some("inlineStr"));
    assert_eq!(style.as_deref(), Some("1"));
    assert_eq!(text, "7");
    // Body infers int, bool, and date (serial + date style).
    let (typ, _, text) = cell(&shape, "A2").expect("A2");
    assert!(typ.is_none());
    assert_eq!(text, "7");
    let (typ, _, text) = cell(&shape, "B2").expect("B2");
    assert_eq!(typ.as_deref(), Some("b"));
    assert_eq!(text, "1");
    let (_, style, text) = cell(&shape, "C2").expect("C2");
    assert_eq!(style.as_deref(), Some("2"));
    let expect = date_to_serial(chrono::NaiveDate::from_ymd_opt(2026, 5, 1).expect("date"));
    assert_eq!(text.parse::<f64>().expect("serial"), expect);

    // --no-infer keeps the body as strings too.
    let opts = CsvToXlsxOptions {
        no_infer: true,
        ..Default::default()
    };
    let xlsx = build_workbook(&rows, &opts).expect("build");
    let shape = part(&xlsx, "xl/worksheets/sheet1.xml");
    let (typ, _, text) = cell(&shape, "B2").expect("B2");
    assert_eq!(typ.as_deref(), Some("inlineStr"));
    assert_eq!(text, "true");
}

#[test]
fn roundtrip_nonascii_matches_upstream_oracle() {
    // Upstream test_csv_roundtrip_nonascii rows.
    let csv = "City,Share,Surname,Active,When\n\
               Z\u{fc}rich,\"12,5%\",\u{424}\u{430}\u{43c}\u{438}\u{43b}\u{438}\u{44f},true,2026-05-01\n\
               Oslo,7,\u{c5}s,false,2026-06-01\n";
    let opts = CsvToXlsxOptions {
        sheet_name: "Import".to_string(),
        ..Default::default()
    };
    let report = convert_bytes(csv.as_bytes(), &opts).expect("convert");
    assert_eq!(report.sheet, "Import");
    assert_eq!(report.rows, 3);

    let shape = part(&report.xlsx, "xl/worksheets/sheet1.xml");
    let (_, _, text) = cell(&shape, "A2").expect("A2");
    assert_eq!(text, "Z\u{fc}rich");
    let (_, _, text) = cell(&shape, "B2").expect("B2");
    assert_eq!(text, "12,5%");
    let (typ, _, text) = cell(&shape, "D2").expect("D2");
    assert_eq!(typ.as_deref(), Some("b"));
    assert_eq!(text, "1");
    let (_, style, _) = cell(&shape, "E2").expect("E2");
    assert_eq!(style.as_deref(), Some("2"));
    let (_, _, text) = cell(&shape, "B3").expect("B3");
    assert_eq!(text, "7");

    // Styling: bold header fill, frozen pane, autofilter, widths.
    let styles = part(&report.xlsx, "xl/styles.xml");
    assert!(styles.contains("DDEBF7"), "{styles}");
    assert!(shape.contains("freeze"), "{shape}");
    assert!(shape.contains("A1:E3"), "{shape}");
    assert!(shape.contains("<cols>"), "{shape}");
    let wb = part(&report.xlsx, "xl/workbook.xml");
    assert!(wb.contains("Import"), "{wb}");

    // Encoding override: utf-8-sig input with BOM converts the same rows.
    let mut bom = b"\xef\xbb\xbf".to_vec();
    bom.extend_from_slice(csv.as_bytes());
    let sig = CsvToXlsxOptions {
        encoding: CsvEncoding::Utf8Sig,
        ..Default::default()
    };
    let report = convert_bytes(&bom, &sig).expect("bom");
    assert_eq!(report.rows, 3);
}

#[test]
fn plain_mode_skips_styling_but_keeps_dates() {
    let rows = vec![vec!["H".to_string()], vec!["2026-05-01".to_string()]];
    let opts = CsvToXlsxOptions {
        plain: true,
        ..Default::default()
    };
    let xlsx = build_workbook(&rows, &opts).expect("build");
    let shape = part(&xlsx, "xl/worksheets/sheet1.xml");
    assert!(!shape.contains("freeze"), "{shape}");
    assert!(!shape.contains("autoFilter"), "{shape}");
    assert!(!shape.contains("<cols>"), "{shape}");
    // Dates stay typed even in plain mode (upstream only skips the style block).
    let (_, style, _) = cell(&shape, "A2").expect("A2");
    assert_eq!(style.as_deref(), Some("2"));
}

#[test]
fn widths_cap_and_datetime_serial() {
    assert_eq!(column_widths(&[vec!["ab".to_string()]]), vec![4.0]);
    assert_eq!(column_widths(&[vec!["a".repeat(100)]]), vec![60.0]);
    assert!(column_widths(&[]).is_empty());
    let dt = chrono::NaiveDate::from_ymd_opt(2026, 5, 1)
        .expect("date")
        .and_hms_opt(12, 30, 0)
        .expect("time");
    let serial = datetime_to_serial(dt);
    assert!(serial > date_to_serial(dt.date()));
    assert!(serial < date_to_serial(dt.date()) + 1.0);
}

#[test]
fn file_roundtrip_and_json_shapes() {
    let input = tmp("in.csv");
    let output = tmp("out.xlsx");
    std::fs::write(&input, "A,B\n1,2\n").expect("write");
    let done = convert_file(&input, &output, &CsvToXlsxOptions::default()).expect("file");
    assert_eq!(done.rows, 2);
    assert_eq!(done.sheet, "Sheet1");
    assert!(output.exists());
    let missing = convert_file(&tmp("nope.csv"), &tmp("o.xlsx"), &CsvToXlsxOptions::default());
    assert!(matches!(missing, Err(CsvToXlsxError::Io(_, _))));

    let ok = success_json("out.xlsx", 3);
    let v: serde_json::Value = serde_json::from_str(&ok).expect("json");
    assert_eq!(v["ok"], true);
    assert_eq!(v["output"], "out.xlsx");
    assert_eq!(v["rows"], 3);
    let err = error_json(&CsvToXlsxError::BadDelimiter(";;".to_string()));
    let v: serde_json::Value = serde_json::from_str(&err).expect("json");
    assert_eq!(v["ok"], false);
}
