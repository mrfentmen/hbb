//! Parity tests for `skills/productivity/pdf/scripts/pdf_read.py` @ a6d60ed.
//!
//! Mirrors the read arms of upstream
//! `skills/productivity/pdf/tests/test_pdf_skill.py` (`test_create_and_meta`,
//! `test_extract_text`, `test_extract_tables`,
//! `test_make_form_lists_all_fields`) against fixture PDFs built by the
//! inline writer below (same shapes the sibling `pdf_make_form` port emits:
//! Helvetica text, positioned table cells, direct-dict AcroForm fields).
//! Encrypted-input arms mirror the upstream encrypt roundtrip contract
//! (`encrypted: true` + note for meta, exit 3 for fields). The FlateDecode
//! fixtures pin both inflate paths with hand-verified vectors (stored block
//! wrapping `BT (Z)Tj ET`, fixed-Huffman block for `A`).
//!
//! `src/lib.rs` is owned by another lane, so this test includes the source
//! directly instead of editing it.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[path = "../src/pdf_read.rs"]
mod pdf_read;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use pdf_read::{
    csv_cell, dump_result, field_type_name, read_fields, read_meta, read_tables, read_text,
    run_request, run_request_bytes, write_table_csvs, ENCRYPTED_FIELDS_MESSAGE,
    ENCRYPTED_META_NOTE, EXIT_ENCRYPTED_FIELDS, EXIT_MISSING_DEPENDENCY, MetaResult, ReadError,
    ReadMode, ReadRequest, SCANNED_NOTE,
};

static CTR: AtomicU64 = AtomicU64::new(0);

fn tmp(name: &str) -> PathBuf {
    let n = CTR.fetch_add(1, Ordering::Relaxed);
    let mut dir = std::env::temp_dir();
    dir.push(format!("pread_{n}_{name}"));
    dir
}

// ------------------------------------------------------------ fixture writer

struct TestPage {
    width: f64,
    height: f64,
    rotate: Option<i64>,
    content: Vec<u8>,
    filter: Option<&'static str>,
    image: bool,
}

fn escape_lit(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

fn frag(x: f64, y: f64, size: f64, text: &str) -> String {
    format!(
        "BT /F1 {size} Tf 1 0 0 1 {x} {y} Tm ({}) Tj ET\n",
        escape_lit(text)
    )
}

fn frag_hex(x: f64, y: f64, size: f64, hex: &str) -> String {
    format!("BT /F1 {size} Tf 1 0 0 1 {x} {y} Tm <{hex}> Tj ET\n")
}

#[allow(clippy::too_many_arguments)]
fn build_pdf(
    pages: Vec<TestPage>,
    info: Vec<(&str, &str)>,
    fields: Vec<String>,
    encrypted: bool,
    emit_xref: bool,
) -> Vec<u8> {
    // Object bodies; object number = index + 1.
    let mut bodies: Vec<Vec<u8>> = Vec::new();
    let alloc = |bodies: &mut Vec<Vec<u8>>, body: Vec<u8>| -> usize {
        bodies.push(body);
        bodies.len()
    };
    let catalog_no = alloc(&mut bodies, Vec::new());
    let pages_no = alloc(&mut bodies, Vec::new());
    let font_no = alloc(&mut bodies, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    let mut kids: Vec<usize> = Vec::new();
    for page in &pages {
        let content_no = alloc(
            &mut bodies,
            stream_obj(&page.content, page.filter, "<< >>"),
        );
        let mut res = format!("<< /Font << /F1 {font_no} 0 R >>");
        if page.image {
            let img_no = alloc(
                &mut bodies,
                stream_obj(
                    b"\x01\x02\x03",
                    None,
                    "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8",
                ),
            );
            res.push_str(&format!(" /XObject << /Im1 {img_no} 0 R >>"));
        }
        res.push_str(" >>");
        let mut dict = format!(
            "<< /Type /Page /Parent {pages_no} 0 R /MediaBox [0 0 {} {}] /Resources {res} /Contents {content_no} 0 R",
            fmt_num(page.width),
            fmt_num(page.height),
        );
        if let Some(r) = page.rotate {
            dict.push_str(&format!(" /Rotate {r}"));
        }
        dict.push_str(" >>");
        kids.push(alloc(&mut bodies, dict.into_bytes()));
    }
    let mut catalog =
        format!("<< /Type /Catalog /Pages {pages_no} 0 R /AcroForm << /Fields [");
    for f in &fields {
        catalog.push_str(f);
        catalog.push(' ');
    }
    catalog.push_str("] >> >>");
    bodies[catalog_no - 1] = catalog.into_bytes();
    let kid_list: Vec<String> = kids.iter().map(|k| format!("{k} 0 R")).collect();
    bodies[pages_no - 1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kid_list.join(" "),
        kids.len()
    )
    .into_bytes();
    let mut trailer = String::new();
    if !info.is_empty() {
        let mut dict = String::from("<<");
        for (k, v) in &info {
            dict.push_str(&format!(" /{k} ({})", escape_lit(v)));
        }
        dict.push_str(" >>");
        let info_no = alloc(&mut bodies, dict.into_bytes());
        trailer.push_str(&format!(" /Info {info_no} 0 R"));
    }
    if encrypted {
        trailer.push_str(" /Encrypt << /Filter /Standard /V 1 >>");
    }
    // Assemble with xref.
    let mut pdf: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets: Vec<usize> = vec![0];
    if emit_xref {
        for (i, body) in bodies.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref_at = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n", bodies.len() + 1).as_bytes());
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for off in offsets.iter().skip(1) {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(b"trailer\n<< ");
        pdf.extend_from_slice(format!("/Size {}", bodies.len() + 1).as_bytes());
        pdf.extend_from_slice(format!(" /Root {catalog_no} 0 R{trailer}").as_bytes());
        pdf.extend_from_slice(b" >>\nstartxref\n");
        pdf.extend_from_slice(format!("{xref_at}\n").as_bytes());
        pdf.extend_from_slice(b"%%EOF\n");
    } else {
        for (i, body) in bodies.iter().enumerate() {
            pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        pdf.extend_from_slice(b"trailer\n<< ");
        pdf.extend_from_slice(format!("/Size {}", bodies.len() + 1).as_bytes());
        pdf.extend_from_slice(format!(" /Root {catalog_no} 0 R{trailer}").as_bytes());
        pdf.extend_from_slice(b" >>\n%%EOF\n");
    }
    pdf
}

fn stream_obj(data: &[u8], filter: Option<&str>, dict_extra: &str) -> Vec<u8> {
    let mut dict = format!("<< /Length {}", data.len());
    if let Some(f) = filter {
        dict.push_str(&format!(" /Filter {f}"));
    }
    // Merge extra dict entries (strip their outer << >>).
    let extra = dict_extra.trim();
    let inner = extra
        .strip_prefix("<<")
        .and_then(|s| s.strip_suffix(">>"))
        .unwrap_or("");
    dict.push_str(inner);
    dict.push_str(" >>\nstream\n");
    let mut out = dict.into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"endstream");
    out
}

fn fmt_num(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 1e12 {
        format!("{}", v as i64)
    } else {
        format!("{v:.2}")
    }
}

fn report_pdf() -> Vec<u8> {
    let mut p1 = String::new();
    p1.push_str(&frag(72.0, 760.0, 16.0, "Quarterly Example Report"));
    p1.push_str(&frag(
        72.0,
        740.0,
        10.0,
        "This is the introduction paragraph with a marker UNIQUEMARK42.",
    ));
    p1.push_str(&frag(100.0, 700.0, 10.0, "Region"));
    p1.push_str(&frag(300.0, 700.0, 10.0, "Units"));
    p1.push_str(&frag(100.0, 685.0, 10.0, "North"));
    p1.push_str(&frag(300.0, 685.0, 10.0, "1250"));
    p1.push_str(&frag(100.0, 670.0, 10.0, "South"));
    p1.push_str(&frag(300.0, 670.0, 10.0, "980"));
    p1.push_str(&frag(72.0, 50.0, 9.0, "Page 1"));
    let mut p2 = String::new();
    p2.push_str(&frag(72.0, 760.0, 14.0, "Appendix"));
    p2.push_str(&frag(72.0, 740.0, 10.0, "Second page content."));
    p2.push_str(&frag(72.0, 50.0, 9.0, "Page 2"));
    build_pdf(
        vec![
            TestPage {
                width: 595.0,
                height: 842.0,
                rotate: None,
                content: p1.into_bytes(),
                filter: None,
                image: false,
            },
            TestPage {
                width: 595.0,
                height: 842.0,
                rotate: None,
                content: p2.into_bytes(),
                filter: None,
                image: false,
            },
        ],
        vec![
            ("Title", "Quarterly Example Report"),
            ("Author", "example-author"),
        ],
        vec![],
        false,
        true,
    )
}

fn form_fields() -> Vec<String> {
    vec![
        "<< /Type /Annot /Subtype /Widget /Rect [160 696 400 716] /FT /Tx /T (surname) /TU () /V (Smith) /DA (/F1 10 Tf 0 g) /F 4 /BS << /W 0.5 >> >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /Rect [160 658 176 674] /FT /Btn /T (agree) /TU () /V /Yes /AS /Yes /F 4 /BS << /W 0.5 >> >>".to_string(),
        "<< /FT /Btn /Ff 32768 /T (color) /TU () /V /blue /Kids [<< /Type /Annot /Subtype /Widget /Rect [160 616 176 632] /AS /Off /F 4 >> << /Type /Annot /Subtype /Widget /Rect [200 616 216 632] /AS /blue /F 4 >>] >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /Rect [160 576 300 596] /FT /Ch /T (size) /TU () /V (small) /Opt [(small) (large)] /F 4 /BS << /W 0.5 >> >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /Rect [160 556 300 576] /FT /Tx /T (empty) /TU () /F 4 >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /Rect [10 10 50 30] /T (notyped) >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /Rect [10 40 50 60] /FT /Foo /T (weird) /V (x) >>".to_string(),
    ]
}

fn form_pdf() -> Vec<u8> {
    let mut content = String::new();
    content.push_str(&frag(72.0, 700.0, 10.0, "Surname"));
    content.push_str(&frag(72.0, 660.0, 10.0, "I agree"));
    content.push_str(&frag(72.0, 620.0, 10.0, "Color"));
    content.push_str(&frag(72.0, 580.0, 10.0, "Size"));
    build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: content.into_bytes(),
            filter: None,
            image: false,
        }],
        vec![],
        form_fields(),
        false,
        true,
    )
}

// ------------------------------------------------------------------ meta

#[test]
fn meta_reports_two_pages_title_author() {
    // Upstream test_create_and_meta.
    let data = report_pdf();
    let meta = read_meta(&data, None).expect("meta");
    let value = meta.to_json();
    assert_eq!(value["encrypted"], serde_json::json!(false));
    assert_eq!(value["page_count"], serde_json::json!(2));
    assert_eq!(value["likely_scanned_pages"], serde_json::json!([]));
    assert!(value.get("note").is_none());
    assert_eq!(
        value["metadata"]["Title"],
        "Quarterly Example Report"
    );
    assert_eq!(value["metadata"]["Author"], "example-author");
    assert_eq!(value["pages"][0]["width"], serde_json::json!(595.0));
    assert_eq!(value["pages"][0]["height"], serde_json::json!(842.0));
    assert_eq!(value["pages"][0]["rotation"], serde_json::json!(0));
    assert_eq!(value["pages"][1]["page"], serde_json::json!(2));
}

#[test]
fn meta_rotation_mirrors_rotate() {
    // Upstream merge/split/rotate arm: /Rotate lands on every page row.
    let data = build_pdf(
        vec![
            TestPage {
                width: 612.0,
                height: 792.0,
                rotate: Some(90),
                content: b"BT (x) Tj ET\n".to_vec(),
                filter: None,
                image: false,
            },
            TestPage {
                width: 612.0,
                height: 792.0,
                rotate: Some(90),
                content: b"BT (y) Tj ET\n".to_vec(),
                filter: None,
                image: false,
            },
        ],
        vec![],
        vec![],
        false,
        true,
    );
    let value = read_meta(&data, None).expect("meta").to_json();
    assert_eq!(value["page_count"], serde_json::json!(2));
    assert!(value["pages"]
        .as_array()
        .expect("pages")
        .iter()
        .all(|p| p["rotation"] == serde_json::json!(90)));
}

#[test]
fn meta_encrypted_reports_note() {
    // Upstream encrypt roundtrip: meta of an encrypted file.
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: b"BT (x) Tj ET\n".to_vec(),
            filter: None,
            image: false,
        }],
        vec![],
        vec![],
        true,
        true,
    );
    let meta = read_meta(&data, None).expect("meta arm");
    assert_eq!(meta, MetaResult::Encrypted);
    let value = meta.to_json();
    assert_eq!(value["encrypted"], serde_json::json!(true));
    assert_eq!(value["note"], ENCRYPTED_META_NOTE);
    assert_eq!(
        value["note"],
        "Provide --password to read metadata of an encrypted file."
    );
    assert!(value.get("page_count").is_none());
}

#[test]
fn meta_scanned_page_heuristic() {
    // Image-only page: no text layer plus an image XObject.
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: Vec::new(),
            filter: None,
            image: true,
        }],
        vec![],
        vec![],
        false,
        true,
    );
    let value = read_meta(&data, None).expect("meta").to_json();
    assert_eq!(value["likely_scanned_pages"], serde_json::json!([1]));
    assert_eq!(value["note"], SCANNED_NOTE);
}

// ------------------------------------------------------------------ text

#[test]
fn text_extracts_markers_per_page() {
    // Upstream test_extract_text.
    let data = report_pdf();
    let result = read_text(&data, None).expect("text");
    assert_eq!(result.page_count, 2);
    assert!(result.pages[0].contains("UNIQUEMARK42"));
    assert!(result.pages[1].contains("Appendix"));
    assert!(result.pages[0].contains("Page 1"));
    let value = result.to_json();
    assert_eq!(value["page_count"], serde_json::json!(2));
    assert_eq!(value["pages"].as_array().expect("pages").len(), 2_usize);
    // Key order mirrors upstream dict order: page_count first.
    let dump = dump_result(&value);
    assert!(dump.starts_with("{\n  \"page_count\""));
    assert!(dump.ends_with("}\n"));
}

#[test]
fn text_without_xref_falls_back_to_object_scan() {
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: frag(72.0, 700.0, 10.0, "NOXREFMARKER").into_bytes(),
            filter: None,
            image: false,
        }],
        vec![],
        vec![],
        false,
        false,
    );
    assert!(!data.windows(4).any(|w| w == b"xref"));
    let result = read_text(&data, None).expect("text");
    assert!(result.pages[0].contains("NOXREFMARKER"));
}

#[test]
fn text_decodes_flate_stored_block() {
    // zlib header + stored (uncompressed) deflate block wrapping
    // `BT (Z)Tj ET`; Adler-32 of the payload is 0x107F02D9.
    let raw: Vec<u8> = vec![
        0x78, 0x01, 0x01, 0x0B, 0x00, 0xF4, 0xFF, 0x42, 0x54, 0x20, 0x28, 0x5A, 0x29,
        0x54, 0x6A, 0x20, 0x45, 0x54, 0x10, 0x7F, 0x02, 0xD9,
    ];
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: raw,
            filter: Some("/FlateDecode"),
            image: false,
        }],
        vec![],
        vec![],
        false,
        true,
    );
    let result = read_text(&data, None).expect("text");
    assert_eq!(result.pages, vec!["Z".to_string()]);
}

#[test]
fn text_decodes_flate_fixed_huffman_block() {
    // zlib header + fixed-Huffman block for `A`: BFINAL=1, BTYPE=01,
    // literal code 01110001 (0x71), EOB 0000000 (Adler-32 0x00410042).
    let raw: Vec<u8> = vec![0x78, 0x01, 0x73, 0x04, 0x00, 0x00, 0x41, 0x00, 0x42];
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: raw,
            filter: Some("/FlateDecode"),
            image: false,
        }],
        vec![],
        vec![],
        false,
        true,
    );
    let result = read_text(&data, None).expect("text");
    assert_eq!(result.pages, vec!["A".to_string()]);
}

#[test]
fn text_keeps_unicode_raw_like_ensure_ascii_false() {
    // UTF-16BE hex string for "Фамилия".
    let content = frag_hex(72.0, 700.0, 10.0, "FEFF04240430043C0438043B044F0438044F");
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: content.into_bytes(),
            filter: None,
            image: false,
        }],
        vec![],
        vec![],
        false,
        true,
    );
    let result = read_text(&data, None).expect("text");
    assert!(result.pages[0].contains("Фамилия"));
    let dump = dump_result(&result.to_json());
    assert!(dump.contains("Фамилия"));
    assert!(!dump.contains("\\u"));
}

#[test]
fn text_encrypted_fails() {
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: b"BT (x) Tj ET\n".to_vec(),
            filter: None,
            image: false,
        }],
        vec![],
        vec![],
        true,
        true,
    );
    let err = read_text(&data, None).unwrap_err();
    assert_eq!(err.exit_code(), 1);
    assert!(matches!(err, ReadError::Encrypted));
}

// ----------------------------------------------------------------- tables

#[test]
fn tables_extract_rows_and_csv() {
    // Upstream test_extract_tables.
    let data = report_pdf();
    let result = read_tables(&data, None).expect("tables");
    assert!(result.table_count() >= 1);
    assert_eq!(result.tables[0].page, 1);
    assert_eq!(result.tables[0].index, 0);
    assert_eq!(result.tables[0].rows[0], vec!["Region", "Units"]);
    assert!(result.tables[0].rows.contains(&vec![
        "North".to_string(),
        "1250".to_string()
    ]));
    let dir = tmp("csvs");
    let written = write_table_csvs(&result.tables, dir.to_str().expect("utf8"))
        .expect("csv");
    assert_eq!(written.len(), 1_usize);
    assert!(written[0].ends_with("page1_table0.csv"));
    let body = std::fs::read_to_string(&written[0]).expect("read csv");
    assert!(body.contains("Region"));
    assert!(body.starts_with("Region,Units\r\nNorth,1250\r\nSouth,980\r\n"));
    // JSON shape mirrors upstream, csv_files only with --csv-dir.
    let plain = result.to_json(false, vec![]);
    assert!(plain.get("csv_files").is_none());
    let with_csv = result.to_json(true, written.clone());
    assert_eq!(
        with_csv["csv_files"],
        serde_json::Value::Array(
            written.into_iter().map(serde_json::Value::from).collect()
        )
    );
}

#[test]
fn tables_single_two_cell_line_is_not_a_table() {
    // Guard pin: one two-fragment line is prose, not a ruling-based table.
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: format!(
                "{}{}",
                frag(100.0, 700.0, 10.0, "Key:"),
                frag(300.0, 700.0, 10.0, "value")
            )
            .into_bytes(),
            filter: None,
            image: false,
        }],
        vec![],
        vec![],
        false,
        true,
    );
    let result = read_tables(&data, None).expect("tables");
    assert_eq!(result.table_count(), 0_usize);
}

#[test]
fn tables_empty_csv_files_list_when_no_tables() {
    // Upstream: --csv-dir still yields the (empty) csv_files key.
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: frag(72.0, 700.0, 10.0, "just prose").into_bytes(),
            filter: None,
            image: false,
        }],
        vec![],
        vec![],
        false,
        true,
    );
    let result = read_tables(&data, None).expect("tables");
    assert_eq!(result.table_count(), 0_usize);
    let dir = tmp("empty_csvs");
    let written = write_table_csvs(&result.tables, dir.to_str().expect("utf8"))
        .expect("csv");
    assert!(written.is_empty());
    let value = result.to_json(true, written);
    assert_eq!(value["csv_files"], serde_json::json!([]));
}

#[test]
fn csv_cell_quotes_minimally() {
    assert_eq!(csv_cell("plain"), "plain");
    assert_eq!(csv_cell("a,b"), "\"a,b\"");
    assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(csv_cell("l1\nl2"), "\"l1\nl2\"");
}

// ----------------------------------------------------------------- fields

#[test]
fn fields_roundtrip_makeform_shapes() {
    // Upstream test_make_form_lists_all_fields (read half).
    let data = form_pdf();
    let result = read_fields(&data, None).expect("fields");
    let value = result.to_json();
    let fields = value["fields"].as_object().expect("fields");
    for name in ["surname", "agree", "color", "size", "empty", "notyped", "weird"] {
        assert!(fields.contains_key(name), "missing {name}");
    }
    assert_eq!(result.field_count(), 7_usize);
    assert_eq!(fields["surname"]["type"], "text");
    assert_eq!(fields["surname"]["value"], "Smith");
    assert!(fields["surname"].get("options").is_none());
    assert_eq!(fields["agree"]["options"], serde_json::json!(["/Off", "/Yes"]));
    assert_eq!(fields["color"]["value"], "/blue");
    let mut opts: Vec<String> = fields["size"]["options"]
        .as_array()
        .expect("options")
        .iter()
        .map(|v| v.as_str().expect("str").to_string())
        .collect();
    opts.sort();
    assert_eq!(opts, vec!["large", "small"]);
    assert_eq!(fields["empty"]["value"], serde_json::Value::Null);
    assert_eq!(fields["notyped"]["type"], "None");
    assert_eq!(fields["weird"]["type"], "/Foo");
    // Label text is drawn on the page, not just stored in the widget.
    let text = read_text(&data, None).expect("text");
    assert!(text.pages[0].contains("Surname"));
    assert!(text.pages[0].contains("Size"));
}

#[test]
fn fields_encrypted_exits_3_with_upstream_message() {
    let data = build_pdf(
        vec![TestPage {
            width: 595.0,
            height: 842.0,
            rotate: None,
            content: b"BT (x) Tj ET\n".to_vec(),
            filter: None,
            image: false,
        }],
        vec![],
        vec![],
        true,
        true,
    );
    let err = read_fields(&data, None).unwrap_err();
    assert!(matches!(err, ReadError::EncryptedFields));
    assert_eq!(err.to_string(), ENCRYPTED_FIELDS_MESSAGE);
    assert_eq!(
        err.to_string(),
        "File is encrypted; pass --password."
    );
    assert_eq!(err.exit_code(), EXIT_ENCRYPTED_FIELDS);
    assert_eq!(err.exit_code(), 3);
}

#[test]
fn field_type_names_match_upstream_map() {
    assert_eq!(field_type_name(Some("Tx")), "text");
    assert_eq!(field_type_name(Some("Btn")), "button");
    assert_eq!(field_type_name(Some("Ch")), "choice");
    assert_eq!(field_type_name(Some("Sig")), "signature");
    assert_eq!(field_type_name(None), "None");
    assert_eq!(field_type_name(Some("Foo")), "/Foo");
}

// ------------------------------------------------------------------ request

#[test]
fn request_modes_dispatch_and_contract() {
    let data = report_pdf();
    let text_req = ReadRequest::new("report.pdf", ReadMode::Text);
    assert_eq!(text_req.csv_dir, None);
    assert_eq!(text_req.password, None);
    let (value, files) = run_request_bytes(&text_req, &data).expect("text req");
    assert_eq!(value["page_count"], serde_json::json!(2));
    assert!(files.is_empty());

    let tables_req = ReadRequest {
        csv_dir: Some(tmp("req_csvs").to_string_lossy().into_owned()),
        ..ReadRequest::new("report.pdf", ReadMode::Tables)
    };
    let (value, files) = run_request_bytes(&tables_req, &data).expect("tables req");
    assert!(value["table_count"].as_u64().expect("count") >= 1);
    assert_eq!(files.len(), 1_usize);

    let meta_req = ReadRequest::new("report.pdf", ReadMode::Meta);
    let (value, _) = run_request_bytes(&meta_req, &data).expect("meta req");
    assert_eq!(value["encrypted"], serde_json::json!(false));

    let form_data = form_pdf();
    let fields_req = ReadRequest {
        password: None,
        ..ReadRequest::new("form.pdf", ReadMode::Fields)
    };
    let (value, _) = run_request_bytes(&fields_req, &form_data).expect("fields req");
    assert_eq!(value["field_count"], serde_json::json!(7));

    // Missing dependency exit number is kept for the CLI contract.
    assert_eq!(EXIT_MISSING_DEPENDENCY, 2);
}

#[test]
fn request_missing_file_is_io() {
    let req = ReadRequest::new("/nonexistent-dir/missing.pdf", ReadMode::Text);
    let err = run_request(&req).unwrap_err();
    assert!(matches!(err, ReadError::Io(_)));
    assert_eq!(err.exit_code(), 1);
}
