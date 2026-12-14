//! Parity tests for `skills/productivity/microsoft-office/scripts/docx_edit.py`
//! @ `a6d60ed` (250 LOC) with the `replace_in_paragraph` semantics from
//! `skills/productivity/microsoft-office/scripts/docx_common.py`.
//!
//! Upstream oracle: `skills/productivity/microsoft-office/tests/test_docx_skill.py`
//! (`TestEdit`: replace preserves formatting, set-cell, insert/delete,
//! apply-style; `TestNormalize`: split-run merging; `TestFields`:
//! toc + page-numbers via edit). Fixtures are minimal hand-built `.docx`
//! zips exercising body paragraphs, split runs, tables, headers, footers,
//! and styles; no `python-docx`, no network.
//!
//! Evidence tier: unit. Deferred: `cargo test -p hermes-tools --test
//! parity_docx_edit` (agent execution disabled).

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use hermes_tools::docx_edit::{
    add_page_numbers, apply_style, delete_paragraph, insert_paragraph, insert_toc,
    normalize_paragraph_xml, normalize_runs, replace_in_docx, replace_in_paragraph_xml,
    set_table_cell,
};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn tmp_path(name: &str) -> PathBuf {
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("docxedit_{n}"));
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir.join(name)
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

fn read_part(docx: &Path, name: &str) -> String {
    let file = File::open(docx).expect("open docx");
    let mut zf = zip::ZipArchive::new(file).expect("valid zip");
    let mut entry = zf
        .by_name(name)
        .unwrap_or_else(|_| panic!("missing part {name}"));
    let mut s = String::new();
    entry.read_to_string(&mut s).expect("read part");
    s
}

fn has_part(docx: &Path, name: &str) -> bool {
    let file = File::open(docx).expect("open docx");
    zip::ZipArchive::new(file)
        .expect("valid zip")
        .file_names()
        .any(|n| n == name)
}

fn doc_wrap(body_inner: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W}"><w:body>{body_inner}<w:sectPr/></w:body></w:document>"#
    )
    .into_bytes()
}

fn styles_xml() -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="{W}"><w:style w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:styleId="Heading1"><w:name w:val="Heading 1"/></w:style><w:style w:styleId="Heading2"><w:name w:val="Heading 2"/></w:style></w:styles>"#
    )
    .into_bytes()
}

fn content_types_xml() -> Vec<u8> {
    br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#
        .to_vec()
}

fn document_rels_xml() -> Vec<u8> {
    br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#
        .to_vec()
}

fn para_runs_xml(runs: &[(&str, &str)]) -> String {
    // (text, rpr-inner) pairs; rpr-inner "" means no rPr.
    let mut s = String::from("<w:p>");
    for (text, rpr) in runs {
        s.push_str("<w:r>");
        if !rpr.is_empty() {
            s.push_str(&format!("<w:rPr>{rpr}</w:rPr>"));
        }
        s.push_str(&format!("<w:t xml:space=\"preserve\">{text}</w:t></w:r>"));
    }
    s.push_str("</w:p>");
    s
}

fn is_elem(n: roxmltree::Node, name: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(W) && n.tag_name().name() == name
}

/// Top-level body paragraph texts (python-docx `Document.paragraphs` order).
fn body_texts(doc_xml: &str) -> Vec<String> {
    let doc = roxmltree::Document::parse(doc_xml).expect("parse document.xml");
    let body = doc
        .descendants()
        .find(|n| is_elem(*n, "body"))
        .expect("w:body");
    body.children()
        .filter(|n| is_elem(*n, "p"))
        .map(|p| {
            p.descendants()
                .filter(|n| is_elem(*n, "t"))
                .filter_map(|t| t.text())
                .collect()
        })
        .collect()
}

/// (text, bold, italic) per run of the first body paragraph.
fn first_para_runs(doc_xml: &str) -> Vec<(String, bool, bool)> {
    let doc = roxmltree::Document::parse(doc_xml).expect("parse document.xml");
    let body = doc
        .descendants()
        .find(|n| is_elem(*n, "body"))
        .expect("w:body");
    let para = body
        .children()
        .find(|n| is_elem(*n, "p"))
        .expect("first w:p");
    para.children()
        .filter(|n| is_elem(*n, "r"))
        .map(|r| {
            let text: String = r
                .descendants()
                .filter(|n| is_elem(*n, "t"))
                .filter_map(|t| t.text())
                .collect();
            let mut bold = false;
            let mut italic = false;
            for rpr in r.children().filter(|n| is_elem(*n, "rPr")) {
                for inner in rpr.children().filter(|n| n.is_element()) {
                    if is_elem(inner, "b") {
                        bold = true;
                    }
                    if is_elem(inner, "i") {
                        italic = true;
                    }
                }
            }
            (text, bold, italic)
        })
        .collect()
}

/// XML of the run holding `needle` (for formatting assertions).
fn run_around(doc_xml: &str, needle: &str) -> String {
    let pos = doc_xml
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle}"));
    let start = doc_xml[..pos].rfind("<w:r").expect("run start");
    let end = doc_xml[pos..]
        .find("</w:r>")
        .map(|p| pos + p + "</w:r>".len())
        .expect("run end");
    doc_xml[start..end].to_string()
}

fn rich_docx(path: &Path) {
    let para = para_runs_xml(&[
        ("plain ", ""),
        ("boldbit", "<w:b/>"),
        (" italicbit", "<w:i/>"),
        (" underbit", "<w:u w:val=\"single\"/>"),
    ]);
    let table = r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr><w:tblGrid><w:gridCol/><w:gridCol/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>Name</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Qty</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>Widget</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>3</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>Gadget</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>5</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let trailing = para_runs_xml(&[("After the break.", "")]);
    let mut m = HashMap::new();
    m.insert(
        "word/document.xml".to_string(),
        doc_wrap(&format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Main Title</w:t></w:r></w:p>{para}{table}{trailing}"#
        )),
    );
    m.insert("word/styles.xml".to_string(), styles_xml());
    write_zip(path, &m);
}

#[test]
fn replace_preserves_formatting() {
    // Upstream TestEdit::test_replace_preserves_formatting.
    let input = tmp_path("rich.docx");
    rich_docx(&input);
    let out = tmp_path("replaced.docx");
    let n = replace_in_docx(&input, &out, "boldbit", "REPLACED", false).expect("replace");
    assert_eq!(n, 1);
    let doc = read_part(&out, "word/document.xml");
    assert!(doc.contains("REPLACED"), "replacement lands in document");
    assert!(!doc.contains("boldbit"), "needle fully replaced");
    let run = run_around(&doc, "REPLACED");
    assert!(run.contains("<w:b/>"), "formatting survives: {run}");
}

#[test]
fn replace_spanning_runs_collapses_into_first() {
    // Needle split across runs (upstream cross-run branch).
    let input = tmp_path("split.docx");
    let mut m = HashMap::new();
    m.insert(
        "word/document.xml".to_string(),
        doc_wrap(&para_runs_xml(&[("bo", ""), ("ldbit", "<w:b/>")])),
    );
    m.insert("word/styles.xml".to_string(), styles_xml());
    write_zip(&input, &m);
    let out = tmp_path("split_out.docx");
    let n = replace_in_docx(&input, &out, "boldbit", "X", false).expect("replace");
    assert_eq!(n, 1);
    let doc = read_part(&out, "word/document.xml");
    assert!(!doc.contains("boldbit"), "spanning needle gone");
    assert!(doc.contains(">X<"), "replacement text present");
}

#[test]
fn replace_body_only_skips_headers_footers() {
    let input = tmp_path("hf.docx");
    let mut m = HashMap::new();
    m.insert(
        "word/document.xml".to_string(),
        doc_wrap(&para_runs_xml(&[("BODY needle", "")])),
    );
    m.insert("word/styles.xml".to_string(), styles_xml());
    m.insert(
        "word/header1.xml".to_string(),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:hdr xmlns:w="{W}"><w:p><w:r><w:t>HEAD needle</w:t></w:r></w:p></w:hdr>"#
        )
        .into_bytes(),
    );
    write_zip(&input, &m);
    let out_all = tmp_path("all.docx");
    assert_eq!(
        replace_in_docx(&input, &out_all, "needle", "N", false).expect("replace"),
        2,
        "headers included by default"
    );
    let out_body = tmp_path("body.docx");
    assert_eq!(
        replace_in_docx(&input, &out_body, "needle", "N", true).expect("replace"),
        1,
        "body-only skips the header"
    );
    let hdr = read_part(&out_body, "word/header1.xml");
    assert!(hdr.contains("needle"), "header untouched in body-only mode");
}

#[test]
fn replace_empty_needle_is_zero() {
    let input = tmp_path("empty_find.docx");
    rich_docx(&input);
    let out = tmp_path("empty_find_out.docx");
    assert_eq!(
        replace_in_docx(&input, &out, "", "X", false).expect("replace"),
        0
    );
}

#[test]
fn replace_in_paragraph_xml_counts_within_run() {
    let para = para_runs_xml(&[("aaa aaa", "")]);
    let (next, n) = replace_in_paragraph_xml(&para, "aaa", "b");
    assert_eq!(n, 2);
    assert!(next.contains(">b b<"), "both occurrences replaced: {next}");
}

#[test]
fn set_cell_updates_text() {
    // Upstream TestEdit::test_set_cell.
    let input = tmp_path("cell.docx");
    rich_docx(&input);
    let out = tmp_path("cell_out.docx");
    set_table_cell(&input, &out, 0, 1, 1, "99").expect("set-cell");
    let doc = read_part(&out, "word/document.xml");
    assert!(doc.contains(">99<"), "new cell text present");
    assert!(doc.contains("Widget"), "sibling cell untouched");
    assert!(!doc.contains(">3<"), "old cell text gone");
}

#[test]
fn set_cell_out_of_range_fails() {
    let input = tmp_path("cell_range.docx");
    rich_docx(&input);
    let out = tmp_path("cell_range_out.docx");
    for (table, row, col) in [(9, 0, 0), (0, 9, 0), (0, 0, 9)] {
        let err = set_table_cell(&input, &out, table, row, col, "x").expect_err("must fail");
        assert!(
            err.to_string().contains("out of range"),
            "typed range error, got: {err}"
        );
    }
}

#[test]
fn insert_and_delete_round_trip() {
    // Upstream TestEdit::test_insert_and_delete.
    let input = tmp_path("ins.docx");
    let mut m = HashMap::new();
    m.insert(
        "word/document.xml".to_string(),
        doc_wrap(&(para_runs_xml(&[("first", "")]) + &para_runs_xml(&[("second", "")]))),
    );
    m.insert("word/styles.xml".to_string(), styles_xml());
    write_zip(&input, &m);
    let ins = tmp_path("ins_out.docx");
    insert_paragraph(&input, &ins, 0, "Inserted first", None).expect("insert");
    assert_eq!(
        body_texts(&read_part(&ins, "word/document.xml"))[0],
        "Inserted first"
    );
    let del = tmp_path("del_out.docx");
    delete_paragraph(&ins, &del, 0).expect("delete");
    assert_eq!(
        body_texts(&read_part(&del, "word/document.xml"))[0],
        "first",
        "deletion removes the inserted paragraph"
    );
}

#[test]
fn insert_appends_past_end_before_sectpr() {
    let input = tmp_path("append.docx");
    let mut m = HashMap::new();
    m.insert(
        "word/document.xml".to_string(),
        doc_wrap(&para_runs_xml(&[("only", "")])),
    );
    m.insert("word/styles.xml".to_string(), styles_xml());
    write_zip(&input, &m);
    let out2 = tmp_path("append_out2.docx");
    insert_paragraph(&input, &out2, 99, "tail", None).expect("append");
    let texts = body_texts(&read_part(&out2, "word/document.xml"));
    assert_eq!(texts, vec!["only".to_string(), "tail".to_string()]);
    let doc = read_part(&out2, "word/document.xml");
    assert!(
        doc.find("tail").unwrap() < doc.find("<w:sectPr").unwrap(),
        "appended paragraph stays before sectPr"
    );
}

#[test]
fn insert_with_style_resolves_name_to_id() {
    let input = tmp_path("ins_style.docx");
    let mut m = HashMap::new();
    m.insert(
        "word/document.xml".to_string(),
        doc_wrap(&para_runs_xml(&[("only", "")])),
    );
    m.insert("word/styles.xml".to_string(), styles_xml());
    write_zip(&input, &m);
    let out = tmp_path("ins_style_out.docx");
    insert_paragraph(&input, &out, 0, "styled", Some("Heading 2")).expect("insert");
    let doc = read_part(&out, "word/document.xml");
    assert!(
        doc.contains("w:val=\"Heading2\""),
        "style name maps to style id: {doc}"
    );
    let bad = tmp_path("ins_style_bad.docx");
    let err = insert_paragraph(&input, &bad, 0, "x", Some("Ghost")).expect_err("unknown style");
    assert!(err.to_string().contains("Ghost"), "names the style: {err}");
}

#[test]
fn apply_style_sets_pstyle() {
    // Upstream TestEdit::test_apply_style.
    let input = tmp_path("style.docx");
    rich_docx(&input);
    let before = read_part(&input, "word/document.xml");
    let idx = body_texts(&before)
        .iter()
        .position(|t| t == "After the break.")
        .expect("target paragraph");
    let out = tmp_path("style_out.docx");
    apply_style(&input, &out, idx, "Heading 2").expect("style");
    let doc = read_part(&out, "word/document.xml");
    let para_start = doc.find("After the break.").expect("target kept");
    let p_open = doc[..para_start].rfind("<w:p").expect("paragraph start");
    let p_end = doc[para_start..]
        .find("</w:p>")
        .map(|p| para_start + p)
        .expect("paragraph end");
    let para = &doc[p_open..p_end];
    assert!(
        para.contains("w:val=\"Heading2\""),
        "style applied to the right paragraph: {para}"
    );
}

#[test]
fn style_errors_are_typed() {
    let input = tmp_path("style_err.docx");
    rich_docx(&input);
    let out = tmp_path("style_err_out.docx");
    let err = apply_style(&input, &out, 0, "Ghost").expect_err("unknown style");
    assert!(err.to_string().contains("Ghost"), "names the style: {err}");
    let err = apply_style(&input, &out, 99, "Heading 2").expect_err("bad index");
    assert!(
        err.to_string().contains("out of range"),
        "range error: {err}"
    );
    let err = delete_paragraph(&input, &out, 99).expect_err("bad index");
    assert!(
        err.to_string().contains("out of range"),
        "range error: {err}"
    );
}

#[test]
fn normalize_merges_split_runs() {
    // Upstream TestNormalize::test_merges_split_runs.
    let input = tmp_path("norm.docx");
    let mut m = HashMap::new();
    let para = para_runs_xml(&[
        ("Hel", ""),
        ("lo wo", ""),
        ("rld", ""),
        ("BOLD1", "<w:b/>"),
        ("BOLD2", "<w:b/>"),
        ("ital", "<w:i/>"),
    ]);
    m.insert("word/document.xml".to_string(), doc_wrap(&para));
    m.insert("word/styles.xml".to_string(), styles_xml());
    write_zip(&input, &m);
    let out = tmp_path("norm_out.docx");
    let merged = normalize_runs(&input, &out).expect("normalize");
    assert_eq!(merged, 3, "2 plain merges + 1 bold merge");
    let runs = first_para_runs(&read_part(&out, "word/document.xml"));
    let texts: Vec<&str> = runs.iter().map(|(t, _, _)| t.as_str()).collect();
    assert_eq!(texts, vec!["Hello world", "BOLD1BOLD2", "ital"]);
    assert!(runs[1].1, "bold survives the merge");
    assert!(runs[2].2, "italic survives the merge");
}

#[test]
fn normalize_paragraph_xml_skips_break_runs() {
    let para = "<w:p><w:r><w:t xml:space=\"preserve\">a</w:t></w:r>\
<w:r><w:br/></w:r>\
<w:r><w:t xml:space=\"preserve\">a</w:t></w:r></w:p>";
    let (next, merged) = normalize_paragraph_xml(para);
    assert_eq!(merged, 0, "break run blocks merging");
    assert_eq!(next, para, "paragraph untouched");
}

#[test]
fn toc_and_page_numbers() {
    // Upstream TestFields::test_toc_and_page_numbers_via_edit.
    let input = tmp_path("fields.docx");
    let mut m = HashMap::new();
    m.insert(
        "word/document.xml".to_string(),
        doc_wrap(&para_runs_xml(&[("Chapter body", "")])),
    );
    m.insert("word/styles.xml".to_string(), styles_xml());
    m.insert(
        "word/footer1.xml".to_string(),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:ftr xmlns:w="{W}"><w:p><w:r><w:t>Page footer</w:t></w:r></w:p></w:ftr>"#
        )
        .into_bytes(),
    );
    write_zip(&input, &m);
    let with_toc = tmp_path("fields_toc.docx");
    insert_toc(&input, &with_toc, 0).expect("toc");
    let doc = read_part(&with_toc, "word/document.xml");
    assert!(doc.contains("TOC \\o"), "TOC field instruction");
    assert!(doc.contains("fldChar"), "complex field runs");
    // Still a parseable document.
    roxmltree::Document::parse(&doc).expect("document.xml stays well-formed");
    let with_pages = tmp_path("fields_pages.docx");
    add_page_numbers(&with_toc, &with_pages).expect("page-numbers");
    let footers = read_part(&with_pages, "word/footer1.xml");
    assert!(footers.contains("PAGE"), "PAGE field: {footers}");
    assert!(footers.contains("NUMPAGES"), "NUMPAGES field: {footers}");
    assert!(footers.contains("Page footer"), "existing footer text kept");
    let doc2 = read_part(&with_pages, "word/document.xml");
    assert!(doc2.contains("TOC \\o"), "TOC survives page-numbers");
}

#[test]
fn page_numbers_creates_missing_footer() {
    let input = tmp_path("nofooter.docx");
    let mut m = HashMap::new();
    m.insert(
        "word/document.xml".to_string(),
        doc_wrap(&para_runs_xml(&[("body", "")])),
    );
    m.insert("word/styles.xml".to_string(), styles_xml());
    m.insert("[Content_Types].xml".to_string(), content_types_xml());
    m.insert(
        "word/_rels/document.xml.rels".to_string(),
        document_rels_xml(),
    );
    write_zip(&input, &m);
    let out = tmp_path("nofooter_out.docx");
    add_page_numbers(&input, &out).expect("page-numbers");
    assert!(has_part(&out, "word/footer1.xml"), "footer part created");
    let footers = read_part(&out, "word/footer1.xml");
    assert!(footers.contains("PAGE") && footers.contains("NUMPAGES"));
}

#[test]
fn invalid_docx_errors() {
    let bad = tmp_path("bad.docx");
    std::fs::write(&bad, b"this is not a zip file").expect("write bad");
    let out = tmp_path("bad_out.docx");
    let err = replace_in_docx(&bad, &out, "a", "b", false).expect_err("must fail");
    assert!(
        err.to_string().contains("Not a valid DOCX"),
        "typed package error: {err}"
    );
}
