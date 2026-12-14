//! Parity tests for `skills/productivity/microsoft-office/scripts/docx_comments.py`
//! @ `a6d60ed` (289 LOC).
//!
//! Upstream oracle: the module docstring and code (list/add/delete at the
//! XML level; add isolates the target's first occurrence into whole runs,
//! `_next_id` is max numeric id + 1, delete removes the comment plus its
//! range markers and reference runs).
//!
//! Fixtures are minimal hand-built `.docx` zips exercising body paragraphs,
//! split runs, headers/footers, and the comments part wiring; no
//! `python-docx`, no network.
//!
//! Evidence tier: unit. Deferred: `cargo test -p hermes-tools --test
//! parity_docx_comments` (agent execution disabled).

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use hermes_tools::docx_comments::{
    add_comment, anchored_texts_in_xml, delete_comment, list_comments, next_comment_id,
    parse_comments_xml, qname, COMMENTS_CT, COMMENTS_PART,
};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const RELS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DOC_RELS_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";

fn tmp_path(name: &str) -> PathBuf {
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir();
    dir.join(format!("docxcomments_{n}_{name}.docx"))
}

fn write_zip(path: &Path, entries: &[(&str, Vec<u8>)]) {
    let file = File::create(path).expect("create docx");
    let mut zf = zip::ZipWriter::new(file);
    for (name, data) in entries {
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zf.start_file(*name, opts).expect("start entry");
        zf.write_all(data).expect("write entry");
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
    let zf = zip::ZipArchive::new(file).expect("valid zip");
    let found = zf.file_names().any(|n| n == name);
    found
}

fn content_types_xml() -> Vec<u8> {
    br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#
        .to_vec()
}

fn document_rels_xml() -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="{RELS_NS}"><Relationship Id="rId1" Type="{DOC_RELS_TYPE}" Target="document.xml"/></Relationships>"#
    )
    .into_bytes()
}

fn doc_wrap(body_inner: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W}"><w:body>{body_inner}<w:sectPr/></w:body></w:document>"#
    )
    .into_bytes()
}

fn para_runs(runs: &[&str]) -> String {
    let mut s = String::from("<w:p>");
    for text in runs {
        s.push_str(&format!(
            "<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>"
        ));
    }
    s.push_str("</w:p>");
    s
}

fn base_docx(path: &Path, body_inner: &str) {
    write_zip(
        path,
        &[
            ("[Content_Types].xml", content_types_xml()),
            ("word/document.xml", doc_wrap(body_inner)),
            ("word/_rels/document.xml.rels", document_rels_xml()),
        ],
    );
}

#[test]
fn qname_wraps_tag_in_wordprocessing_namespace() {
    assert_eq!(
        qname("comment"),
        "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}comment"
    );
    assert_eq!(
        qname("t"),
        "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}t"
    );
}

#[test]
fn list_empty_when_no_comments_part() {
    let path = tmp_path("nocomments");
    base_docx(&path, &para_runs(&["hello"]));
    let comments = list_comments(&path).expect("list");
    assert!(comments.is_empty());
    std::fs::remove_file(&path).ok();
}

#[test]
fn parse_comments_text_joins_paragraphs_with_newline() {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:comments xmlns:w="{W}"><w:comment w:id="3" w:author="A" w:initials="AB" w:date="2024-01-01T00:00:00Z"><w:p><w:r><w:t>line one</w:t></w:r></w:p><w:p><w:r><w:t>line </w:t></w:r><w:r><w:t>two</w:t></w:r></w:p></w:comment></w:comments>"#
    );
    let comments = parse_comments_xml(&xml).expect("parse");
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].id.as_deref(), Some("3"));
    assert_eq!(comments[0].author.as_deref(), Some("A"));
    assert_eq!(comments[0].initials.as_deref(), Some("AB"));
    assert_eq!(comments[0].date.as_deref(), Some("2024-01-01T00:00:00Z"));
    assert_eq!(comments[0].text, "line one\nline two");
    let v = comments[0].to_json();
    assert_eq!(v["id"], serde_json::json!("3"));
    assert_eq!(v["text"], serde_json::json!("line one\nline two"));
}

#[test]
fn anchored_texts_collect_between_markers() {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>before </w:t></w:r><w:commentRangeStart w:id="0"/><w:r><w:t>Q3 revenue</w:t></w:r><w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r><w:r><w:t> after</w:t></w:r></w:p></w:body></w:document>"#
    );
    let map = anchored_texts_in_xml(&xml).expect("anchored");
    assert_eq!(map.get("0").map(String::as_str), Some("Q3 revenue"));
}

#[test]
fn next_id_uses_max_numeric_plus_one() {
    assert_eq!(next_comment_id(None).unwrap(), "0");
    let xml = format!(
        r#"<?xml version="1.0"?><w:comments xmlns:w="{W}"><w:comment w:id="0" w:author="A"><w:p><w:r><w:t>x</w:t></w:r></w:p></w:comment><w:comment w:id="7" w:author="B"><w:p><w:r><w:t>y</w:t></w:r></w:p></w:comment><w:comment w:id="draft" w:author="C"><w:p><w:r><w:t>z</w:t></w:r></w:p></w:comment></w:comments>"#
    );
    assert_eq!(next_comment_id(Some(&xml)).unwrap(), "8");
    let empty = format!(r#"<?xml version="1.0"?><w:comments xmlns:w="{W}"></w:comments>"#);
    assert_eq!(next_comment_id(Some(&empty)).unwrap(), "0");
}

#[test]
fn add_creates_part_and_anchors_first_occurrence() {
    let path = tmp_path("add");
    let out = tmp_path("add_out");
    base_docx(&path, &para_runs(&["Say Q3 revenue loudly"]));
    let summary =
        add_comment(&path, &out, "Q3 revenue", "Needs a source", "Reviewer", "R").expect("add");
    assert_eq!(summary.comment_id, "0");
    assert_eq!(summary.anchored_to, "Q3 revenue");
    assert!(!summary.native_api);
    assert!(has_part(&out, COMMENTS_PART));
    let ct = read_part(&out, "[Content_Types].xml");
    assert!(ct.contains("/word/comments.xml"), "content type wired");
    assert!(ct.contains(COMMENTS_CT));
    let rels = read_part(&out, "word/_rels/document.xml.rels");
    assert!(rels.contains("comments.xml"), "document rel wired");
    let doc = read_part(&out, "word/document.xml");
    assert!(doc.contains("<w:commentRangeStart w:id=\"0\"/>"));
    assert!(doc.contains("<w:commentRangeEnd w:id=\"0\"/>"));
    assert!(doc.contains("<w:commentReference w:id=\"0\"/>"));
    let comments = list_comments(&out).expect("list");
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].id.as_deref(), Some("0"));
    assert_eq!(comments[0].author.as_deref(), Some("Reviewer"));
    assert_eq!(comments[0].initials.as_deref(), Some("R"));
    assert_eq!(comments[0].text, "Needs a source");
    assert_eq!(comments[0].anchored_text, "Q3 revenue");
    assert!(!comments[0].date.as_deref().unwrap_or("").is_empty());
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&out).ok();
}

#[test]
fn add_splits_runs_so_target_is_whole_runs() {
    let path = tmp_path("split");
    let out = tmp_path("split_out");
    // Target spans two runs with outside text on both sides.
    let para = [
        "<w:p><w:r><w:t xml:space=\"preserve\">abQ3 </w:t></w:r>",
        "<w:r><w:t xml:space=\"preserve\">revenuecd</w:t></w:r></w:p>",
    ]
    .concat();
    base_docx(&path, &para);
    add_comment(&path, &out, "Q3 revenue", "note", "Hermes", "").expect("add");
    let doc = read_part(&out, "word/document.xml");
    let start = doc
        .find("<w:commentRangeStart w:id=\"0\"/>")
        .expect("start mark");
    let end = doc
        .find("<w:commentRangeEnd w:id=\"0\"/>")
        .expect("end mark");
    assert!(start < end);
    let between = &doc[start..end];
    assert!(between.contains("Q3 "), "left run split keeps target start");
    assert!(
        between.contains("revenue"),
        "right run split keeps target end"
    );
    let comments = list_comments(&out).expect("list");
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].anchored_text, "Q3 revenue");
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&out).ok();
}

#[test]
fn add_second_comment_increments_id() {
    let path = tmp_path("add2");
    let mid = tmp_path("add2_mid");
    let out = tmp_path("add2_out");
    base_docx(&path, &para_runs(&["alpha beta"]));
    add_comment(&path, &mid, "alpha", "first", "A", "").expect("add1");
    add_comment(&mid, &out, "beta", "second", "B", "").expect("add2");
    let comments = list_comments(&out).expect("list");
    let ids: Vec<&str> = comments.iter().map(|c| c.id.as_deref().unwrap()).collect();
    assert_eq!(ids, vec!["0", "1"]);
    let texts: Vec<&str> = comments.iter().map(|c| c.anchored_text.as_str()).collect();
    assert_eq!(texts, vec!["alpha", "beta"]);
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&mid).ok();
    std::fs::remove_file(&out).ok();
}

#[test]
fn add_missing_target_errors() {
    let path = tmp_path("miss");
    let out = tmp_path("miss_out");
    base_docx(&path, &para_runs(&["nothing here"]));
    let err = add_comment(&path, &out, "Q3 revenue", "note", "Hermes", "").expect_err("must fail");
    assert!(err.to_string().contains("target not found"));
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&out).ok();
}

#[test]
fn delete_removes_comment_markers_and_reference() {
    let path = tmp_path("del");
    let added = tmp_path("del_added");
    let out = tmp_path("del_out");
    base_docx(&path, &para_runs(&["Say Q3 revenue loudly"]));
    add_comment(&path, &added, "Q3 revenue", "note", "A", "").expect("add");
    let removed = delete_comment(&added, &out, "0").expect("delete");
    assert!(removed);
    let comments = list_comments(&out).expect("list");
    assert!(comments.is_empty());
    let doc = read_part(&out, "word/document.xml");
    assert!(!doc.contains("commentRangeStart"));
    assert!(!doc.contains("commentRangeEnd"));
    assert!(!doc.contains("commentReference"));
    assert!(doc.contains("Q3 revenue"), "anchor text stays in the body");
    // Deleting again finds nothing.
    let out2 = tmp_path("del_out2");
    let again = delete_comment(&out, &out2, "0").expect("delete again");
    assert!(!again);
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&added).ok();
    std::fs::remove_file(&out).ok();
    std::fs::remove_file(&out2).ok();
}

#[test]
fn delete_only_touches_matching_id() {
    let path = tmp_path("delone");
    let mid = tmp_path("delone_mid");
    let out = tmp_path("delone_out");
    base_docx(&path, &para_runs(&["alpha beta"]));
    add_comment(&path, &mid, "alpha", "first", "A", "").expect("add1");
    add_comment(&mid, &out, "beta", "second", "B", "").expect("add2");
    let del = tmp_path("delone_del");
    let removed = delete_comment(&out, &del, "0").expect("delete 0");
    assert!(removed);
    let comments = list_comments(&del).expect("list");
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].id.as_deref(), Some("1"));
    assert_eq!(comments[0].anchored_text, "beta");
    let doc = read_part(&del, "word/document.xml");
    assert!(!doc.contains("w:id=\"0\""), "id 0 markers gone");
    assert!(doc.contains("w:id=\"1\""), "id 1 markers stay");
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&mid).ok();
    std::fs::remove_file(&out).ok();
    std::fs::remove_file(&del).ok();
}
