//! Parity oracles for
//! `skills/productivity/microsoft-office/scripts/xlsx_edit.py` @ a6d60ed.
//!
//! Mirrors the edit-path oracles in upstream
//! `skills/productivity/microsoft-office/tests/test_xlsx_skill.py`
//! (`test_edit_existing`, `test_tables_create_append_list`,
//! `test_names_hyperlinks_notes`, `test_sheet_protection`): rename/copy,
//! insert-rows ordering, inferred `--set` types (unicode, float, ISO date,
//! formula), JSON `--append` rows, table add/append with range extension,
//! defined names, hyperlinks, notes, protection with unlock, and the
//! `fullCalcOnLoad` recalc flag. The file is rebuilt from in-memory OOXML
//! fixtures (no `openpyxl`); assertions read the rewritten parts back.
//! Tier: `unit`.

use std::io::Write;

use hermes_tools::xlsx_edit::{
    apply_bytes, apply_file, cell_ref, col_letter, error_json, excel_serial, hash_sheet_password,
    infer_value, parse_assignment, parse_colon_pair, parse_hyperlink_spec, parse_idx,
    parse_note_spec, parse_range, parse_table_spec, range_string, split_cell_ref, success_json,
    tables_json, EditPlan, InferredValue, TableAppend, TableInfo, XlsxEditError,
};

const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn tmp(name: &str) -> std::path::PathBuf {
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::AtomicU64::Relaxed);
    std::env::temp_dir().join(format!("xe_{n}_{name}"))
}

fn zip_parts(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, xml) in parts {
            w.start_file(*name, opts).unwrap();
            w.write_all(xml.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }
    buf.into_inner()
}

fn content_types(extra: &str) -> String {
    format!(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
        <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
        <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
        <Override PartName=\"/xl/worksheets/sheet2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
        <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
        <Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml\"/>\
        {extra}</Types>"
    )
}

fn root_rels() -> String {
    format!(
        "<Relationships xmlns=\"{NS_PKG_REL}\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>\
        </Relationships>"
    )
}

fn workbook_xml() -> String {
    format!(
        "<workbook xmlns=\"{NS_S}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
        <sheets><sheet name=\"Notes\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Data\" sheetId=\"2\" r:id=\"rId2\"/></sheets>\
        <calcPr fullCalcOnLoad=\"0\"/></workbook>"
    )
}

fn workbook_rels() -> String {
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
    <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
    <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet2.xml\"/>\
    <Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
    <Relationship Id=\"rId4\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings\" Target=\"sharedStrings.xml\"/>\
    </Relationships>"
        .to_string()
}

fn styles_xml() -> String {
    format!(
        "<styleSheet xmlns=\"{NS_S}\"><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
        <fills count=\"1\"><fill><patternFill patternType=\"none\"/></fill></fills>\
        <borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
        <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
        <cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs></styleSheet>"
    )
}

fn shared_xml() -> String {
    format!(
        "<sst xmlns=\"{NS_S}\" count=\"1\" uniqueCount=\"1\"><si><t>Zürich</t></si></sst>"
    )
}

fn sheet_xml(rows: &str, extra: &str) -> String {
    format!(
        "<worksheet xmlns=\"{NS_S}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
        <sheetData>{rows}</sheetData>{extra}</worksheet>"
    )
}

fn book() -> Vec<u8> {
    zip_parts(&[
        ("[Content_Types].xml", &content_types("")),
        ("_rels/.rels", &root_rels()),
        ("xl/workbook.xml", &workbook_xml()),
        ("xl/_rels/workbook.xml.rels", &workbook_rels()),
        ("xl/styles.xml", &styles_xml()),
        ("xl/sharedStrings.xml", &shared_xml()),
        (
            "xl/worksheets/sheet1.xml",
            &sheet_xml("<row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>hdr</t></is></c></row>", ""),
        ),
        (
            "xl/worksheets/sheet2.xml",
            &sheet_xml(
                "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c></row>",
                "",
            ),
        ),
    ])
}

fn part_bytes(xlsx: &[u8], name: &str) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(xlsx)).unwrap();
    let mut f = zip.by_name(name).unwrap();
    let mut buf = Vec::new();
    use std::io::Read;
    f.read_to_end(&mut buf).unwrap();
    buf
}

fn part_text(xlsx: &[u8], name: &str) -> String {
    String::from_utf8(part_bytes(xlsx, name)).unwrap()
}

fn sheet_names(xlsx: &[u8]) -> Vec<String> {
    let wb = part_text(xlsx, "xl/workbook.xml");
    let doc = roxmltree::Document::parse(&wb).unwrap();
    doc.descendants()
        .filter(|n| {
            n.is_element()
                && n.tag_name().namespace() == Some(NS_S)
                && n.tag_name().name() == "sheet"
        })
        .map(|n| n.attribute("name").unwrap_or("").to_string())
        .collect()
}

// ---------------------------------------------------------------------------
// Pure inference (upstream `infer`)
// ---------------------------------------------------------------------------

#[test]
fn infer_formula_bool_int_float_date_datetime_text() {
    assert_eq!(
        infer_value("=SUM(B2:C2)").unwrap(),
        InferredValue::Formula("=SUM(B2:C2)".to_string())
    );
    assert_eq!(infer_value("true").unwrap(), InferredValue::Bool(true));
    assert_eq!(infer_value("FALSE").unwrap(), InferredValue::Bool(false));
    assert_eq!(infer_value("42").unwrap(), InferredValue::Int(42));
    assert_eq!(
        infer_value("99.5").unwrap(),
        InferredValue::Float("99.5".to_string())
    );
    assert_eq!(
        infer_value("2026-12-24").unwrap(),
        InferredValue::Date(chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap())
    );
    assert!(matches!(
        infer_value("2026-01-01T10:00:00").unwrap(),
        InferredValue::DateTime(_)
    ));
    assert_eq!(
        infer_value("Änderung").unwrap(),
        InferredValue::Text("Änderung".to_string())
    );
}

#[test]
fn infer_rejects_nonfinite_and_keeps_underscore_text() {
    assert!(matches!(
        infer_value("nan"),
        Err(XlsxEditError::BadNumber(_))
    ));
    assert!(matches!(
        infer_value("inf"),
        Err(XlsxEditError::BadNumber(_))
    ));
    // Python int("1_0") accepts underscores; the port keeps such input text.
    assert_eq!(
        infer_value("1_0").unwrap(),
        InferredValue::Text("1_0".to_string())
    );
}

#[test]
fn infer_integral_float_keeps_dot_zero() {
    assert_eq!(
        infer_value("1000.0").unwrap(),
        InferredValue::Float("1000.0".to_string())
    );
    // Python str() pads small/large magnitudes ("1e-07", "1e+16").
    assert!(matches!(infer_value("1e-7").unwrap(), InferredValue::Float(s) if s == "1e-07"));
}

// ---------------------------------------------------------------------------
// Index, addressing, spec parsers
// ---------------------------------------------------------------------------

#[test]
fn parse_idx_plain_and_count() {
    assert_eq!(parse_idx("3").unwrap(), (3, 1));
    assert_eq!(parse_idx("2:4").unwrap(), (2, 4));
    for bad in ["0", "1:0", "x", "", "2:3:4", "-1"] {
        assert!(parse_idx(bad).is_err(), "{bad} must fail");
    }
}

#[test]
fn cell_addressing_round_trip() {
    assert_eq!(split_cell_ref("B2").unwrap(), (2, 2));
    assert_eq!(split_cell_ref("AA10").unwrap(), (27, 10));
    assert_eq!(cell_ref(2, 2), "B2");
    assert_eq!(col_letter(0), "A");
    assert_eq!(col_letter(26), "AA");
    assert_eq!(parse_range("A1:C9").unwrap(), (1, 1, 3, 9));
    assert_eq!(parse_range("D4").unwrap(), (4, 4, 4, 4));
    assert_eq!(range_string(1, 1, 3, 9), "A1:C9");
    for bad in ["$B$2", "B0", "B", "2", "A1:B2:C3"] {
        assert!(split_cell_ref(bad).is_err() || parse_range(bad).is_err());
    }
}

#[test]
fn spec_parsers_mirror_split_shapes() {
    assert_eq!(
        parse_colon_pair("Data:Main", "--rename-sheet").unwrap(),
        ("Data".to_string(), "Main".to_string())
    );
    assert!(parse_colon_pair("NoColon", "--rename-sheet").is_err());
    assert_eq!(
        parse_assignment("B1=", "--set").unwrap(),
        ("B1".to_string(), String::new())
    );
    assert!(parse_assignment("=v", "--set").is_err());
    let t = parse_table_spec("Sales:A1:C9").unwrap();
    assert_eq!(t.style, "TableStyleMedium9");
    assert_eq!(parse_table_spec("Extra:D1:E2:Light").unwrap().style, "Light");
    assert!(parse_table_spec("NoRange").is_err());
    let h = parse_hyperlink_spec("D1=https://example.com/more|More").unwrap();
    assert_eq!(h.text, "More");
    let h2 = parse_hyperlink_spec("A1=https://example.com/docs").unwrap();
    assert_eq!(h2.text, "");
    let n = parse_note_spec("D1=see more|Reviewer").unwrap();
    assert_eq!(n.author, "Reviewer");
    let n2 = parse_note_spec("B1=quarterly rate").unwrap();
    assert_eq!(n2.author, "xlsx-skill");
}

#[test]
fn password_hash_is_stable_and_empty_is_salt_only() {
    assert_eq!(hash_sheet_password(""), "CE4B");
    let a = hash_sheet_password("your-password");
    assert_eq!(a.len(), 4);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(a, hash_sheet_password("your-password"));
    assert_ne!(a, hash_sheet_password("other"));
}

#[test]
fn json_shapes_match_upstream_keys() {
    let ok = success_json("out.xlsx", "Notes", &["set B1".to_string()]);
    let v: serde_json::Value = serde_json::from_str(&ok).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["output"], "out.xlsx");
    assert_eq!(v["sheet"], "Notes");
    assert_eq!(v["changes"][0], "set B1");
    let err = error_json(&XlsxEditError::SheetNotFound("Nope".to_string()));
    let v: serde_json::Value = serde_json::from_str(&err).unwrap();
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("Nope"));
    let t = tables_json(
        "T",
        &[TableInfo {
            name: "Stock".to_string(),
            reference: "A1:B4".to_string(),
            style: Some("TableStyleLight1".to_string()),
        }],
    );
    let v: serde_json::Value = serde_json::from_str(&t).unwrap();
    assert_eq!(v["tables"]["Stock"]["ref"], "A1:B4");
}

// ---------------------------------------------------------------------------
// Executor: rename / copy / structural / set / append / recalc
// ---------------------------------------------------------------------------

#[test]
fn edit_existing_mirrors_upstream_order_and_changes() {
    let mut plan = EditPlan::default();
    plan.sheet = Some("Notes".to_string());
    plan.renames.push(("Data".to_string(), "Main".to_string()));
    plan.copies.push(("Notes".to_string(), "Backup".to_string()));
    plan.sets.push(("B1".to_string(), "Änderung".to_string()));
    plan.sets.push(("C1".to_string(), "99.5".to_string()));
    plan.sets.push(("D1".to_string(), "2026-12-24".to_string()));
    plan.sets.push(("E1".to_string(), "=SUM(C1:C1)".to_string()));
    plan.appends.push("[\"appended\", 1, false]".to_string());
    plan.insert_rows.push((1, 1));
    plan.recalc = true;

    let out = apply_bytes(&book(), &plan).unwrap();
    assert_eq!(out.sheet, "Notes");
    assert_eq!(
        out.changes,
        vec![
            "rename Data->Main",
            "copy Notes->Backup",
            "insert_rows 1x1",
            "set B1",
            "set C1",
            "set D1",
            "set E1",
            "append row 3",
            "fullCalcOnLoad",
        ]
    );
    let xlsx = out.xlsx.expect("edit saves bytes");
    // Valid zip with the renamed/copied sheets.
    let mut names = sheet_names(&xlsx);
    names.sort();
    assert_eq!(names, vec!["Backup", "Main", "Notes"]);
    // Insert ran before --set: B1 written after the shift; original A1
    // ("hdr") moved to A2; the JSON row appended at row 3.
    let sheet = part_text(&xlsx, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<c r=\"A2\" t=\"inlineStr\"><is><t>hdr</t></is></c>"));
    assert!(sheet.contains("<c r=\"B1\" t=\"inlineStr\"><is><t>Änderung</t></is></c>"));
    assert!(sheet.contains("<c r=\"C1\"><v>99.5</v></c>"));
    assert!(sheet.contains("<c r=\"E1\"><f>SUM(C1:C1)</f></c>"));
    assert!(sheet.contains("<c r=\"A3\" t=\"inlineStr\"><is><t>appended</t></is></c>"));
    assert!(sheet.contains("<c r=\"B3\"><v>1</v></c>"));
    assert!(sheet.contains("<c r=\"C3\" t=\"b\"><v>0</v></c>"));
    // Date serial with a date style index (integral serials keep `.0`,
    // mirroring Python `str()`).
    let serial =
        excel_serial(chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(), 0);
    assert!(serial > 46_000.0 && serial < 47_000.0);
    assert!(sheet.contains(&format!("<c r=\"D1\" s=\"1\"><v>{}.0</v></c>", serial as i64)));
    // Recalc flag on the workbook.
    assert!(part_text(&xlsx, "xl/workbook.xml").contains("fullCalcOnLoad=\"1\""));
    // Copy preserved values (shared string inlined).
    let backup = part_text(&xlsx, "xl/worksheets/sheet3.xml");
    assert!(backup.contains("hdr"));
}

#[test]
fn delete_rows_and_cols_drop_covered_cells() {
    let mut plan = EditPlan::default();
    plan.sheet = Some("Notes".to_string());
    plan.sets.push(("A1".to_string(), "a".to_string()));
    plan.sets.push(("A2".to_string(), "b".to_string()));
    plan.sets.push(("B1".to_string(), "c".to_string()));
    let first = apply_bytes(&book(), &plan).unwrap().xlsx.unwrap();
    let mut del = EditPlan::default();
    del.sheet = Some("Notes".to_string());
    del.delete_rows.push((1, 1));
    del.delete_cols.push((1, 1));
    let second = apply_bytes(&first, &del).unwrap().xlsx.unwrap();
    let sheet = part_text(&second, "xl/worksheets/sheet1.xml");
    // Row 1 and column A are gone; old B1 ("c") shifted to A1.
    assert!(!sheet.contains(">a<") && !sheet.contains(">b<"));
    assert!(sheet.contains("<c r=\"A1\" t=\"inlineStr\"><is><t>c</t></is></c>"));
    assert_eq!(
        apply_bytes(&first, &del).unwrap().changes,
        vec!["delete_rows 1x1", "delete_cols 1x1"]
    );
}

#[test]
fn edit_rejects_unknown_sheet_and_missing_parts() {
    let mut plan = EditPlan::default();
    plan.sheet = Some("Nope".to_string());
    assert!(matches!(
        apply_bytes(&book(), &plan),
        Err(XlsxEditError::SheetNotFound(_))
    ));
    let mut dup = EditPlan::default();
    dup.renames.push(("Data".to_string(), "Notes".to_string()));
    assert!(matches!(
        apply_bytes(&book(), &dup),
        Err(XlsxEditError::SheetExists(_))
    ));
    assert!(matches!(
        apply_bytes(b"not a zip", &EditPlan::default()),
        Err(XlsxEditError::NotXlsx(_))
    ));
    let mut bad_json = EditPlan::default();
    bad_json.appends.push("{\"nope\": true}".to_string());
    assert!(matches!(
        apply_bytes(&book(), &bad_json),
        Err(XlsxEditError::BadRowJson(_, _))
    ));
}

// ---------------------------------------------------------------------------
// Tables, names, hyperlinks, notes, protection
// ---------------------------------------------------------------------------

fn table_fixture() -> Vec<u8> {
    let sheet = sheet_xml(
        "<row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>Item</t></is></c><c r=\"B1\" t=\"inlineStr\"><is><t>Qty</t></is></c></row>\
         <row r=\"2\"><c r=\"A2\" t=\"inlineStr\"><is><t>a</t></is></c><c r=\"B2\"><v>1</v></c></row>\
         <row r=\"3\"><c r=\"A3\" t=\"inlineStr\"><is><t>b</t></is></c><c r=\"B3\"><v>2</v></c></row>",
        "<tableParts count=\"1\"><tablePart r:id=\"rId5\"/></tableParts>",
    );
    let table = "<table xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" id=\"1\" name=\"Stock\" displayName=\"Stock\" ref=\"A1:B3\"><autoFilter ref=\"A1:B3\"/><tableStyleInfo name=\"TableStyleLight1\" showRowStripes=\"1\"/></table>";
    zip_parts(&[
        ("[Content_Types].xml", &content_types("<Override PartName=\"/xl/tables/table1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml\"/>")),
        ("_rels/.rels", &root_rels()),
        ("xl/workbook.xml", &workbook_xml()),
        (
            "xl/_rels/workbook.xml.rels",
            &workbook_rels(),
        ),
        ("xl/styles.xml", &styles_xml()),
        ("xl/sharedStrings.xml", &shared_xml()),
        ("xl/worksheets/sheet1.xml", &sheet),
        (
            "xl/worksheets/sheet2.xml",
            &sheet_xml("<row r=\"1\"><c r=\"A1\"><v>7</v></c></row>", ""),
        ),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId5\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/table\" Target=\"../tables/table1.xml\"/></Relationships>",
        ),
        ("xl/tables/table1.xml", table),
    ])
}

#[test]
fn table_add_append_extends_ref_and_lists() {
    let mut plan = EditPlan::default();
    plan.sheet = Some("Notes".to_string());
    plan.add_tables.push(parse_table_spec("Extra:D1:E2").unwrap());
    plan.table_appends.push(TableAppend {
        name: "Stock".to_string(),
        row_json: "[\"c\", 3]".to_string(),
    });
    let out = apply_bytes(&table_fixture(), &plan).unwrap();
    assert_eq!(
        out.changes,
        vec!["add_table Extra", "table_append Stock -> A1:B4"]
    );
    let xlsx = out.xlsx.unwrap();
    assert!(part_text(&xlsx, "xl/tables/table1.xml").contains("ref=\"A1:B4\""));
    let sheet = part_text(&xlsx, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<c r=\"A4\" t=\"inlineStr\"><is><t>c</t></is></c>"));
    assert!(sheet.contains("<c r=\"B4\"><v>3</v></c>"));

    // --list-tables reports both tables without saving.
    let mut list = EditPlan::default();
    list.sheet = Some("Notes".to_string());
    list.list_tables = true;
    let listed = apply_bytes(&xlsx, &list).unwrap();
    assert!(listed.xlsx.is_none());
    let tables = listed.tables.expect("listing");
    let mut refs: Vec<(&str, &str)> = tables
        .iter()
        .map(|t| (t.name.as_str(), t.reference.as_str()))
        .collect();
    refs.sort();
    assert_eq!(refs, vec![("Extra", "D1:E2"), ("Stock", "A1:B4")]);
    let style: Vec<&str> = tables
        .iter()
        .filter(|t| t.name == "Stock")
        .map(|t| t.style.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(style, vec!["TableStyleLight1"]);
    let json: serde_json::Value =
        serde_json::from_str(&tables_json("Notes", &tables)).unwrap();
    assert_eq!(json["tables"]["Stock"]["ref"], "A1:B4");
}

#[test]
fn table_append_missing_is_typed() {
    let mut plan = EditPlan::default();
    plan.table_appends.push(TableAppend {
        name: "Missing".to_string(),
        row_json: "[1]".to_string(),
    });
    assert!(matches!(
        apply_bytes(&table_fixture(), &plan),
        Err(XlsxEditError::TableNotFound(_, _))
    ));
}

#[test]
fn names_hyperlinks_notes_round_trip() {
    let mut plan = EditPlan::default();
    plan.sheet = Some("Notes".to_string());
    plan.define_names
        .push(("Extra".to_string(), "'Notes'!$C$1".to_string()));
    plan.define_names
        .push(("Gone".to_string(), "'Notes'!$A$1".to_string()));
    plan.delete_names.push("Gone".to_string());
    plan.hyperlinks
        .push(parse_hyperlink_spec("D1=https://example.com/more|More").unwrap());
    plan.notes
        .push(parse_note_spec("D1=see more|Reviewer").unwrap());
    plan.notes
        .push(parse_note_spec("B1=quarterly rate").unwrap());
    plan.clear_notes.push("B1".to_string());
    let out = apply_bytes(&book(), &plan).unwrap();
    assert_eq!(
        out.changes,
        vec![
            "define_name Extra",
            "define_name Gone",
            "delete_name Gone",
            "hyperlink D1",
            "note D1",
            "note B1",
            "clear_note B1",
        ]
    );
    let xlsx = out.xlsx.unwrap();
    let wb = part_text(&xlsx, "xl/workbook.xml");
    assert!(wb.contains("<definedName name=\"Extra\">'Notes'!$C$1</definedName>"));
    assert!(!wb.contains("name=\"Gone\""));
    let rels = part_text(&xlsx, "xl/worksheets/_rels/sheet1.xml.rels");
    assert!(rels.contains("https://example.com/more"));
    let sheet = part_text(&xlsx, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<hyperlink ref=\"D1\""));
    assert!(sheet.contains("<c r=\"D1\" t=\"inlineStr\"><is><t>More</t></is></c>"));
    let comments = part_text(&xlsx, "xl/comments/comment1.xml");
    assert!(comments.contains("see more"));
    assert!(comments.contains("Reviewer"));
    assert!(!comments.contains("quarterly rate"));
    // Deleting an unknown name is a typed error (upstream KeyError).
    let mut bad = EditPlan::default();
    bad.delete_names.push("Missing".to_string());
    assert!(matches!(
        apply_bytes(&book(), &bad),
        Err(XlsxEditError::NameNotFound(_))
    ));
}

#[test]
fn protect_with_unlock_sets_flag_and_clones_xf() {
    let mut plan = EditPlan::default();
    plan.sheet = Some("Notes".to_string());
    plan.sets.push(("B1".to_string(), "open".to_string()));
    plan.protect = Some("your-password".to_string());
    plan.unlocks.push("B1:B1".to_string());
    let out = apply_bytes(&book(), &plan).unwrap();
    assert_eq!(out.changes, vec!["set B1", "protect Notes (unlocked 1 ranges)"]);
    let xlsx = out.xlsx.unwrap();
    let sheet = part_text(&xlsx, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<sheetProtection"));
    assert!(sheet.contains("sheet=\"1\""));
    assert!(sheet.contains(&format!(
        "password=\"{}\"",
        hash_sheet_password("your-password")
    )));
    // The unlocked cell points at a cloned xf with locked="0".
    let styles = part_text(&xlsx, "xl/styles.xml");
    assert!(styles.contains("<protection locked=\"0\"/>"));
    assert!(sheet.contains("<c r=\"B1\" t=\"inlineStr\" s=\"1\">"));
    // Bare --protect sets the flag with no password hash.
    let mut bare = EditPlan::default();
    bare.protect = Some(String::new());
    let bare_out = apply_bytes(&book(), &bare).unwrap().xlsx.unwrap();
    let bare_sheet = part_text(&bare_out, "xl/worksheets/sheet1.xml");
    assert!(bare_sheet.contains("<sheetProtection sheet=\"1\"/>"));
}

#[test]
fn apply_file_writes_output() {
    let input = tmp("in.xlsx");
    let output = tmp("out.xlsx");
    std::fs::write(&input, book()).unwrap();
    let mut plan = EditPlan::default();
    plan.sets.push(("A9".to_string(), "hi".to_string()));
    let out = apply_file(&input, &output, &plan).unwrap();
    assert_eq!(out.changes, vec!["set A9"]);
    let written = std::fs::read(&output).unwrap();
    assert!(part_text(&written, "xl/worksheets/sheet1.xml").contains(">hi<"));
    assert!(matches!(
        apply_file(tmp("missing.xlsx"), &output, &plan),
        Err(XlsxEditError::Io(_, _))
    ));
}
