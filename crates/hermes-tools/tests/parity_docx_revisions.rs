//! Parity tests for `skills/productivity/microsoft-office/scripts/docx_revisions.py`
//! @ `a6d60ed` (146 LOC).
//!
//! Upstream has no dedicated test file; the module docstring and code are the
//! oracle: list shape `{id, author, date, type, text}`, accept/reject
//! semantics for `w:ins` / `w:del` across body, headers, and footers, and the
//! `resolve()` count (every match counts, even a nested element skipped as
//! already detached).
//!
//! Evidence tier: unit. Deferred: `cargo test -p hermes-tools --test
//! parity_docx_revisions` (agent execution disabled).

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use hermes_tools::docx_revisions::{list_revisions, qname, resolve_docx, RevisionType};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn doc(body_inner: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>KEEP</w:t></w:r>{body_inner}</w:p></w:body></w:document>"#
    )
}

fn part_xml(inner: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:hdr xmlns:w="{W}"><w:p>{inner}</w:p></w:hdr>"#
    )
}

fn write_docx(path: &Path, document_xml: &str, parts: &[(&str, &str)]) {
    let file = File::create(path).expect("create docx");
    let mut zf = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zf.start_file("[Content_Types].xml", opts).unwrap();
    zf.write_all(b"<Types/>").unwrap();
    zf.start_file("word/document.xml", opts).unwrap();
    zf.write_all(document_xml.as_bytes()).unwrap();
    for (name, xml) in parts {
        zf.start_file(*name, opts).unwrap();
        zf.write_all(xml.as_bytes()).unwrap();
    }
    zf.finish().unwrap();
}

fn read_part(path: &Path, name: &str) -> String {
    let file = File::open(path).expect("open docx");
    let mut zf = zip::ZipArchive::new(std::io::BufReader::new(file)).expect("open zip");
    let mut entry = zf.by_name(name).expect("part exists");
    let mut s = String::new();
    entry.read_to_string(&mut s).expect("read part");
    s
}

fn tmp_path(name: &str) -> PathBuf {
    let mut dir = std::env::temp_dir();
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    dir.push(format!("docxrev_{n}_{name}.docx"));
    dir
}

#[test]
fn qname_wraps_tag_in_wordprocessing_namespace() {
    assert_eq!(
        qname("ins"),
        "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}ins"
    );
    assert_eq!(
        qname("del"),
        "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}del"
    );
}

#[test]
fn list_reports_insertion_and_deletion_with_metadata() {
    let path = tmp_path("list");
    let xml = doc(
        r#"<w:ins w:id="7" w:author="Alice" w:date="2024-01-01T00:00:00Z"><w:r><w:t>added</w:t></w:r></w:ins><w:del w:id="8" w:author="Bob" w:date="2024-02-02T00:00:00Z"><w:r><w:delText>removed</w:delText></w:r></w:del>"#,
    );
    write_docx(&path, &xml, &[]);
    let revs = list_revisions(&path).expect("list");
    assert_eq!(revs.len(), 2);
    assert_eq!(revs[0].revision_type, RevisionType::Insertion);
    assert_eq!(revs[0].id.as_deref(), Some("7"));
    assert_eq!(revs[0].author.as_deref(), Some("Alice"));
    assert_eq!(revs[0].date.as_deref(), Some("2024-01-01T00:00:00Z"));
    assert_eq!(revs[0].text, "added");
    assert_eq!(revs[1].revision_type, RevisionType::Deletion);
    assert_eq!(revs[1].id.as_deref(), Some("8"));
    assert_eq!(revs[1].author.as_deref(), Some("Bob"));
    assert_eq!(revs[1].text, "removed");
    let v0 = revs[0].to_json();
    assert_eq!(v0["id"], serde_json::json!("7"));
    assert_eq!(v0["author"], serde_json::json!("Alice"));
    assert_eq!(v0["type"], serde_json::json!("insertion"));
    assert_eq!(v0["text"], serde_json::json!("added"));
    let v1 = revs[1].to_json();
    assert_eq!(v1["type"], serde_json::json!("deletion"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn list_covers_headers_and_footers() {
    let path = tmp_path("hdrftr");
    let header = part_xml(
        r#"<w:ins w:id="9" w:author="H" w:date="2024-03-03T00:00:00Z"><w:r><w:t>head</w:t></w:r></w:ins>"#,
    );
    let footer = part_xml(
        r#"<w:del w:id="10" w:author="F" w:date="2024-04-04T00:00:00Z"><w:r><w:delText>foot</w:delText></w:r></w:del>"#,
    );
    write_docx(
        &path,
        &doc(""),
        &[("word/header1.xml", &header), ("word/footer1.xml", &footer)],
    );
    let revs = list_revisions(&path).expect("list");
    let ids: Vec<&str> = revs.iter().map(|r| r.id.as_deref().unwrap()).collect();
    assert_eq!(ids, vec!["9", "10"]);
    assert_eq!(revs[0].text, "head");
    assert_eq!(revs[1].text, "foot");
    std::fs::remove_file(&path).ok();
}

#[test]
fn accept_all_unwraps_insertions_and_removes_deletions() {
    let path = tmp_path("accept");
    let out = tmp_path("accept_out");
    let xml = doc(
        r#"<w:ins w:id="1" w:author="A" w:date="2024-01-01T00:00:00Z"><w:r><w:t>NEW</w:t></w:r></w:ins><w:del w:id="2" w:author="B" w:date="2024-01-02T00:00:00Z"><w:r><w:delText>OLD</w:delText></w:r></w:del>"#,
    );
    write_docx(&path, &xml, &[]);
    let n = resolve_docx(&path, &out, true, None).expect("accept-all");
    assert_eq!(n, 2);
    let next = read_part(&out, "word/document.xml");
    assert!(next.contains("NEW"), "accepted insertion text stays");
    assert!(next.contains("KEEP"), "untracked text stays");
    assert!(!next.contains("OLD"), "accepted deletion text goes");
    assert!(!next.contains("w:ins"), "no insertion wrapper remains");
    assert!(!next.contains("w:del"), "no deletion wrapper remains");
    let revs = list_revisions(&out).expect("re-list");
    assert!(revs.is_empty(), "nothing left to resolve");
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&out).ok();
}

#[test]
fn reject_all_removes_insertions_and_restores_deletions() {
    let path = tmp_path("reject");
    let out = tmp_path("reject_out");
    let xml = doc(
        r#"<w:ins w:id="1" w:author="A" w:date="2024-01-01T00:00:00Z"><w:r><w:t>NEW</w:t></w:r></w:ins><w:del w:id="2" w:author="B" w:date="2024-01-02T00:00:00Z"><w:r><w:delText>OLD</w:delText></w:r></w:del>"#,
    );
    write_docx(&path, &xml, &[]);
    let n = resolve_docx(&path, &out, false, None).expect("reject-all");
    assert_eq!(n, 2);
    let next = read_part(&out, "word/document.xml");
    assert!(!next.contains("NEW"), "rejected insertion text goes");
    assert!(next.contains("OLD"), "rejected deletion text is restored");
    assert!(next.contains("KEEP"));
    assert!(!next.contains("w:ins"));
    assert!(!next.contains("delText"), "delText renamed to t");
    assert!(!next.contains("w:del"));
    let revs = list_revisions(&out).expect("re-list");
    assert!(revs.is_empty());
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&out).ok();
}

#[test]
fn accept_single_id_only_touches_matching_revision() {
    let path = tmp_path("accept1");
    let out = tmp_path("accept1_out");
    let xml = doc(
        r#"<w:ins w:id="1" w:author="A" w:date="2024-01-01T00:00:00Z"><w:r><w:t>A</w:t></w:r></w:ins><w:ins w:id="2" w:author="A" w:date="2024-01-01T00:00:00Z"><w:r><w:t>B</w:t></w:r></w:ins>"#,
    );
    write_docx(&path, &xml, &[]);
    let n = resolve_docx(&path, &out, true, Some("1")).expect("accept one");
    assert_eq!(n, 1);
    let next = read_part(&out, "word/document.xml");
    assert!(next.contains(">A<"), "accepted text unwrapped");
    assert!(next.contains("w:id=\"2\""), "other revision untouched");
    assert!(!next.contains("w:id=\"1\""), "resolved wrapper gone");
    let revs = list_revisions(&out).expect("re-list");
    assert_eq!(revs.len(), 1);
    assert_eq!(revs[0].id.as_deref(), Some("2"));
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&out).ok();
}

#[test]
fn reject_single_deletion_restores_only_matching() {
    let path = tmp_path("reject1");
    let out = tmp_path("reject1_out");
    let xml = doc(
        r#"<w:del w:id="3" w:author="A" w:date="2024-01-01T00:00:00Z"><w:r><w:delText>X</w:delText></w:r></w:del><w:del w:id="4" w:author="A" w:date="2024-01-01T00:00:00Z"><w:r><w:delText>Y</w:delText></w:r></w:del>"#,
    );
    write_docx(&path, &xml, &[]);
    let n = resolve_docx(&path, &out, false, Some("3")).expect("reject one");
    assert_eq!(n, 1);
    let next = read_part(&out, "word/document.xml");
    assert!(next.contains(">X<"), "restored text present");
    assert!(next.contains("w:id=\"4\""), "other deletion untouched");
    assert!(!next.contains("w:id=\"3\""));
    assert!(next.contains("delText"), "untouched deletion keeps delText");
    let revs = list_revisions(&out).expect("re-list");
    assert_eq!(revs.len(), 1);
    assert_eq!(revs[0].id.as_deref(), Some("4"));
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&out).ok();
}

#[test]
fn missing_id_resolves_zero_and_leaves_file_untouched() {
    let path = tmp_path("miss");
    let out = tmp_path("miss_out");
    let xml = doc(
        r#"<w:ins w:id="5" w:author="A" w:date="2024-01-01T00:00:00Z"><w:r><w:t>Q</w:t></w:r></w:ins>"#,
    );
    write_docx(&path, &xml, &[]);
    let n = resolve_docx(&path, &out, true, Some("99")).expect("missing id");
    assert_eq!(n, 0);
    assert_eq!(read_part(&out, "word/document.xml"), xml);
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&out).ok();
}

#[test]
fn empty_document_lists_nothing_and_resolves_zero() {
    let path = tmp_path("empty");
    let out = tmp_path("empty_out");
    let xml = doc("");
    write_docx(&path, &xml, &[]);
    let revs = list_revisions(&path).expect("list");
    assert!(revs.is_empty());
    let n = resolve_docx(&path, &out, true, None).expect("resolve");
    assert_eq!(n, 0);
    assert_eq!(read_part(&out, "word/document.xml"), xml);
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(&out).ok();
}
