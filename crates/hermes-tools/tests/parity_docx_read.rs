//! Parity tests for `skills/productivity/microsoft-office/scripts/docx_read.py`
//! @ `a6d60ed` (174 LOC).
//!
//! Upstream oracle: `skills/productivity/microsoft-office/tests/test_docx_skill.py`
//! (`TestCreateAndRead`: text round-trip, structure, styles, images,
//! revisions detection, nested tables + header variants; `TestTemplate` body
//! checks; `TestComments` text unchanged). Fixtures are minimal hand-built
//! `.docx` zips exercising body paragraphs, tables, nested tables, headers,
//! footers, styles, media, and tracked-change markers; no `python-docx`, no
//! network.
//!
//! Evidence tier: unit. Deferred: `cargo test -p hermes-tools --test
//! parity_docx_read` (agent execution disabled).

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use hermes_tools::docx_read::{
    cell_text, detect_revisions, extract_images, extract_structure, extract_text, paragraph_text,
    styles_used, table_to_json_string, table_to_rows,
};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn tmp_path(name: &str) -> PathBuf {
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("docxread_{n}_{name}.docx"))
}

fn write_zip(path: &Path, entries: &HashMap<String, Vec<u8>>) {
    let file = File::create(path).expect("create zip");
    let mut zf = zip::ZipWriter::new(file);
    let mut names: Vec<&String> = entries.keys().collect();
    names.sort();
    for name in names {
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zf.start_file(name.as_str(), opts).expect("start entry");
        zf.write_all(&entries[name.as_str()]).expect("write entry");
    }
    zf.finish().expect("finish zip");
}

fn doc_wrap(body_inner: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W}"><w:body>{body_inner}<w:sectPr/></w:body></w:document>"#
    )
    .into_bytes()
}

fn styles_full() -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="{W}"><w:style w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:styleId="Heading1"><w:name w:val="Heading 1"/></w:style><w:style w:styleId="Heading2"><w:name w:val="Heading 2"/></w:style><w:style w:styleId="FancyNote"><w:name w:val="FancyNote"/></w:style><w:style w:styleId="ListBullet"><w:name w:val="List Bullet"/></w:style><w:style w:styleId="ListNumber"><w:name w:val="List Number"/></w:style><w:style w:styleId="TableGrid"><w:name w:val="Table Grid"/></w:style><w:style w:styleId="CustomHead"><w:name w:val="Heading"/></w:style><w:style w:styleId="CharEm"><w:name w:val="Emphasis"/></w:style></w:styles>"#
    )
    .into_bytes()
}

fn hdr(text: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:hdr xmlns:w="{W}"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:hdr>"#
    )
    .into_bytes()
}

fn ftr(text: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:ftr xmlns:w="{W}"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:ftr>"#
    )
    .into_bytes()
}

fn rich_body() -> String {
    let table = r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr><w:tblGrid><w:gridCol/><w:gridCol/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>Name</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Qty</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>Widget</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>3</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>Gadget</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>5</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Main Title</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Section One</w:t></w:r></w:p><w:p><w:r><w:t>plain </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>boldbit</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t> italicbit</w:t></w:r><w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t> underbit</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="FancyNote"/></w:pPr><w:r><w:t>Styled note.</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="ListBullet"/></w:pPr><w:r><w:t>alpha</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="ListBullet"/></w:pPr><w:r><w:t>beta</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="ListNumber"/></w:pPr><w:r><w:t>first</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="ListNumber"/></w:pPr><w:r><w:t>second</w:t></w:r></w:p>{table}<w:p><w:r><w:t>After the break.</w:t></w:r></w:p>"#
    )
}

fn rich_entries() -> HashMap<String, Vec<u8>> {
    let mut m = HashMap::new();
    m.insert("word/document.xml".to_string(), doc_wrap(&rich_body()));
    m.insert("word/styles.xml".to_string(), styles_full());
    m.insert("word/header1.xml".to_string(), hdr("Report header"));
    m.insert("word/footer1.xml".to_string(), ftr("Page footer"));
    m
}

fn png_bytes() -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    v.extend_from_slice(b"fakepngdata");
    v
}

#[test]
fn text_roundtrip_body_tables_headers_footers() {
    // Upstream TestCreateAndRead::test_text_roundtrip.
    let path = tmp_path("rich");
    write_zip(&path, &rich_entries());
    let out = extract_text(&path).expect("extract");
    let body = out.body.join("\n");
    for expected in [
        "Main Title",
        "plain boldbit italicbit underbit",
        "Styled note.",
        "alpha",
        "second",
        "After the break.",
    ] {
        assert!(body.contains(expected), "missing {expected}: {body}");
    }
    assert_eq!(
        out.tables,
        vec![vec![
            vec!["Name".to_string(), "Qty".to_string()],
            vec!["Widget".to_string(), "3".to_string()],
            vec!["Gadget".to_string(), "5".to_string()],
        ]]
    );
    assert!(out.headers.contains(&"Report header".to_string()));
    assert!(out.footers.contains(&"Page footer".to_string()));
    let v = out.to_json();
    assert_eq!(v["tables"][0][0], serde_json::json!(["Name", "Qty"]));
    assert!(v["headers"].as_array().unwrap().iter().any(|h| h == "Report header"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn structure_outline_and_counts() {
    // Upstream TestCreateAndRead::test_structure.
    let path = tmp_path("struct");
    write_zip(&path, &rich_entries());
    let st = extract_structure(&path).expect("structure");
    let outline: Vec<(u32, String)> =
        st.outline.iter().map(|e| (e.level, e.text.clone())).collect();
    assert!(outline.contains(&(1, "Main Title".to_string())));
    assert!(outline.contains(&(2, "Section One".to_string())));
    assert_eq!(st.outline[0].index, 0);
    assert_eq!(st.outline[1].index, 1);
    assert_eq!(st.table_count, 1);
    assert_eq!(st.tables.len(), 1);
    assert_eq!(st.tables[0].rows, 3);
    assert_eq!(st.tables[0].cols, 2);
    assert_eq!(st.paragraph_count, 9);
    assert_eq!(st.section_count, 1);
    let v = st.to_json();
    assert_eq!(v["table_count"], serde_json::json!(1));
    assert_eq!(v["tables"][0], serde_json::json!({"rows": 3, "cols": 2}));
    std::fs::remove_file(&path).ok();
}

#[test]
fn styles_used_lists_everything() {
    // Upstream TestCreateAndRead::test_styles_used.
    let path = tmp_path("styles");
    write_zip(&path, &rich_entries());
    let styles = styles_used(&path).expect("styles");
    for s in ["Heading 1", "FancyNote", "List Bullet", "List Number", "Table Grid"] {
        assert!(styles.contains(&s.to_string()), "missing {s}: {styles:?}");
    }
    let sorted = {
        let mut c = styles.clone();
        c.sort();
        c
    };
    assert_eq!(styles, sorted);
    std::fs::remove_file(&path).ok();
}

#[test]
fn run_character_style_collected() {
    let mut entries = HashMap::new();
    entries.insert(
        "word/document.xml".to_string(),
        doc_wrap(
            r#"<w:p><w:r><w:rPr><w:rStyle w:val="CharEm"/></w:rPr><w:t>em</w:t></w:r></w:p>"#,
        ),
    );
    entries.insert("word/styles.xml".to_string(), styles_full());
    let path = tmp_path("runstyle");
    write_zip(&path, &entries);
    let styles = styles_used(&path).expect("styles");
    assert!(styles.contains(&"Emphasis".to_string()), "{styles:?}");
    std::fs::remove_file(&path).ok();
}

#[test]
fn images_extracted_with_png_magic() {
    // Upstream TestCreateAndRead::test_images_extracted.
    let path = tmp_path("img");
    let mut entries = rich_entries();
    entries.insert("word/media/image1.png".to_string(), png_bytes());
    write_zip(&path, &entries);
    let dir = std::env::temp_dir().join(format!(
        "docxread_media_{}",
        std::sync::atomic::AtomicU64::new(0).fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let images = extract_images(&path, &dir).expect("images");
    assert_eq!(images.len(), 1);
    let data = std::fs::read(&images[0]).expect("read image");
    assert!(data.starts_with(b"\x89PNG"));
    assert!(images[0].ends_with("image1.png"));
    std::fs::remove_file(&path).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn revisions_clean_file_has_no_changes_or_comments() {
    // Upstream TestCreateAndRead::test_revisions_detection.
    let path = tmp_path("cleanrev");
    write_zip(&path, &rich_entries());
    let rev = detect_revisions(&path).expect("revisions");
    assert!(!rev.insertions);
    assert!(!rev.deletions);
    assert!(!rev.format_changes);
    assert!(!rev.comments);
    assert!(!rev.has_tracked_changes);
    let v = rev.to_json();
    assert_eq!(v["has_tracked_changes"], serde_json::json!(false));
    assert_eq!(v["comments"], serde_json::json!(false));
    std::fs::remove_file(&path).ok();
}

#[test]
fn revisions_detect_insert_delete_format_and_comments() {
    let body = r#"<w:p><w:r><w:t>Base </w:t></w:r><w:ins w:id="1" w:author="E"><w:r><w:t>ADDED</w:t></w:r></w:ins><w:del w:id="2" w:author="E"><w:r><w:delText>REMOVED</w:delText></w:r></w:del><w:r><w:rPr><w:rPrChange><w:rPr/></w:rPrChange></w:rPr><w:t>x</w:t></w:r></w:p>"#;
    let mut entries = HashMap::new();
    entries.insert("word/document.xml".to_string(), doc_wrap(body));
    entries.insert(
        "word/comments.xml".to_string(),
        b"<?xml version=\"1.0\"?><comments/>".to_vec(),
    );
    let path = tmp_path("dirtyrev");
    write_zip(&path, &entries);
    let rev = detect_revisions(&path).expect("revisions");
    assert!(rev.insertions);
    assert!(rev.deletions);
    assert!(rev.format_changes);
    assert!(rev.comments);
    assert!(rev.has_tracked_changes);
    std::fs::remove_file(&path).ok();
}

#[test]
fn text_is_accepted_text_inserted_in_deleted_out() {
    let body = r#"<w:p><w:r><w:t>Base </w:t></w:r><w:ins w:id="1" w:author="E"><w:r><w:t>ADDED</w:t></w:r></w:ins><w:del w:id="2" w:author="E"><w:r><w:delText>REMOVED</w:delText></w:r></w:del></w:p>"#;
    let mut entries = HashMap::new();
    entries.insert("word/document.xml".to_string(), doc_wrap(body));
    let path = tmp_path("accepted");
    write_zip(&path, &entries);
    let out = extract_text(&path).expect("extract");
    assert_eq!(out.body, vec!["Base ADDED".to_string()]);
    std::fs::remove_file(&path).ok();
}

#[test]
fn nested_tables_and_header_variants() {
    // Upstream test_text_includes_nested_tables_and_header_variants.
    let outer = r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>outer</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>nested-only</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>after-nested</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let mut entries = HashMap::new();
    entries.insert("word/document.xml".to_string(), doc_wrap(outer));
    entries.insert("word/header1.xml".to_string(), hdr("first-header"));
    entries.insert("word/header2.xml".to_string(), hdr("even-header"));
    entries.insert("word/footer1.xml".to_string(), ftr("only-footer"));
    let path = tmp_path("nested");
    write_zip(&path, &entries);
    let out = extract_text(&path).expect("extract");
    assert_eq!(out.tables.len(), 1);
    assert_eq!(out.tables[0][0][0].split('\n').collect::<Vec<_>>(), vec!["outer", "nested-only", "after-nested"]);
    assert!(out.headers.contains(&"first-header".to_string()));
    assert!(out.headers.contains(&"even-header".to_string()));
    assert!(out.footers.contains(&"only-footer".to_string()));
    std::fs::remove_file(&path).ok();
}

#[test]
fn header_table_renders_python_json_spacing() {
    let mut entries = HashMap::new();
    entries.insert("word/document.xml".to_string(), doc_wrap(r#"<w:p><w:r><w:t>hi</w:t></w:r></w:p>"#));
    entries.insert(
        "word/header1.xml".to_string(),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:hdr xmlns:w="{W}"><w:p><w:r><w:t>H</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:hdr>"#
        )
        .into_bytes(),
    );
    let path = tmp_path("hdrtbl");
    write_zip(&path, &entries);
    let out = extract_text(&path).expect("extract");
    assert!(out.headers.contains(&"H".to_string()));
    assert!(out.headers.iter().any(|h| h == r#"[["a", "b"]]"#), "{:?}", out.headers);
    std::fs::remove_file(&path).ok();
}

#[test]
fn heading_without_number_is_level_one() {
    let mut entries = HashMap::new();
    entries.insert(
        "word/document.xml".to_string(),
        doc_wrap(r#"<w:p><w:pPr><w:pStyle w:val="CustomHead"/></w:pPr><w:r><w:t>Bare</w:t></w:r></w:p>"#),
    );
    entries.insert("word/styles.xml".to_string(), styles_full());
    let path = tmp_path("barehead");
    write_zip(&path, &entries);
    let st = extract_structure(&path).expect("structure");
    assert_eq!(st.outline.len(), 1);
    assert_eq!(st.outline[0].level, 1);
    assert_eq!(st.outline[0].text, "Bare");
    std::fs::remove_file(&path).ok();
}

#[test]
fn unit_helpers_match_upstream_semantics() {
    // cell flattening + python-style table JSON + paragraph join.
    assert_eq!(table_to_json_string(&[vec!["a".to_string(), "b".to_string()]]), r#"[["a", "b"]]"#);
    let xml = format!(
        r#"<w:tbl xmlns:w="{W}"><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t></w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#
    );
    let doc = roxmltree::Document::parse(&xml).expect("parse");
    let tbl = doc.root().children().find(|n| n.is_element()).unwrap();
    assert_eq!(table_to_rows(tbl), vec![vec!["x".to_string(), String::new()]]);
    let pxml = format!(
        r#"<w:p xmlns:w="{W}"><w:r><w:t>a</w:t></w:r><w:ins><w:r><w:t>b</w:t></w:r></w:ins><w:del><w:r><w:delText>c</w:delText></w:r></w:del></w:p>"#
    );
    let pdoc = roxmltree::Document::parse(&pxml).expect("parse");
    let p = pdoc.root().children().find(|n| n.is_element()).unwrap();
    assert_eq!(paragraph_text(p), "ab");
    let tcxml = format!(
        r#"<w:tc xmlns:w="{W}"><w:p><w:r><w:t></w:t></w:r></w:p><w:p><w:r><w:t>k</w:t></w:r></w:p></w:tc>"#
    );
    let tdoc = roxmltree::Document::parse(&tcxml).expect("parse");
    let tc = tdoc.root().children().find(|n| n.is_element()).unwrap();
    assert_eq!(cell_text(tc), "k");
}

#[test]
fn error_arms() {
    let missing = tmp_path("nope.docx");
    let err = extract_text(&missing).expect_err("missing");
    assert!(!err.0.is_empty());
    let bad = tmp_path("bad.docx");
    std::fs::write(&bad, b"this is not a zip file").expect("write");
    let err = extract_text(&bad).expect_err("bad zip");
    assert!(err.0.contains("Not a valid DOCX"), "{err}");
    let err = extract_structure(&bad).expect_err("bad zip struct");
    assert!(err.0.contains("Not a valid DOCX"), "{err}");
    let err = styles_used(&bad).expect_err("bad zip styles");
    assert!(err.0.contains("Not a valid DOCX"), "{err}");
    let err = detect_revisions(&bad).expect_err("bad zip rev");
    assert!(err.0.contains("Not a valid DOCX"), "{err}");
    let mut entries = HashMap::new();
    entries.insert("[Content_Types].xml".to_string(), b"<Types/>".to_vec());
    let nodoc = tmp_path("nodoc.docx");
    write_zip(&nodoc, &entries);
    let err = extract_text(&nodoc).expect_err("no document");
    assert!(err.0.contains("missing word/document.xml"), "{err}");
    let _ = std::fs::remove_file(&bad);
    let _ = std::fs::remove_file(&nodoc);
    let _ = std::fs::remove_file(&missing);
}
