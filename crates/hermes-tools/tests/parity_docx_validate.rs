//! Parity tests for `skills/productivity/microsoft-office/scripts/docx_validate.py`
//! @ `a6d60ed` (156 LOC).
//!
//! Upstream oracle: `skills/productivity/microsoft-office/tests/test_docx_skill.py`
//! (`TestValidate`: healthy file passes, not-a-zip, dangling rel plus
//! empty image, missing style; `TestFields` healthy output stays valid).
//! Fixtures are built in memory with `zip`; no `python-docx`, no network.
//!
//! Evidence tier: unit. Deferred: `cargo test -p hermes-tools --test
//! parity_docx_validate` (agent execution disabled).

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use hermes_tools::docx_validate::{is_supported_image, rel_target, validate};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PR: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

fn tmp_path(name: &str) -> PathBuf {
    let mut dir = std::env::temp_dir();
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    dir.push(format!("docxval_{n}_{name}.docx"));
    dir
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

fn content_types() -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="{CT}"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#
    )
    .into_bytes()
}

fn package_rels() -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{PR}"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#
    )
    .into_bytes()
}

fn document_rels_empty() -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{PR}"/>"#
    )
    .into_bytes()
}

fn document_plain() -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W}" xmlns:r="{R}"><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>"#
    )
    .into_bytes()
}

fn styles_normal() -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="{W}"><w:style w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#
    )
    .into_bytes()
}

fn healthy_entries(extra: HashMap<String, Vec<u8>>) -> HashMap<String, Vec<u8>> {
    let mut map: HashMap<String, Vec<u8>> = HashMap::new();
    map.insert("[Content_Types].xml".to_string(), content_types());
    map.insert("_rels/.rels".to_string(), package_rels());
    map.insert("word/document.xml".to_string(), document_plain());
    map.insert(
        "word/_rels/document.xml.rels".to_string(),
        document_rels_empty(),
    );
    map.insert("word/styles.xml".to_string(), styles_normal());
    for (k, v) in extra {
        map.insert(k, v);
    }
    map
}

fn png_bytes() -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    v.extend_from_slice(b"fakepngdata");
    v
}

fn codes(path: &Path) -> (bool, Vec<String>, Vec<String>) {
    let report = validate(path);
    let codes = report
        .issues
        .iter()
        .map(|i| i.code.clone())
        .collect::<Vec<_>>();
    let severities = report
        .issues
        .iter()
        .map(|i| i.severity.as_str().to_string())
        .collect::<Vec<_>>();
    (report.ok, codes, severities)
}

#[test]
fn healthy_package_with_png_passes() {
    // Upstream TestValidate::test_healthy_file_passes and TestFields output check.
    let path = tmp_path("healthy");
    let mut extra: HashMap<String, Vec<u8>> = HashMap::new();
    extra.insert("word/media/image1.png".to_string(), png_bytes());
    write_zip(&path, &healthy_entries(extra));
    let report = validate(&path);
    assert!(report.ok);
    assert!(report.issues.iter().all(|i| i.severity.as_str() != "error"));
    assert!(!report.issues.iter().any(|i| i.code == "empty-image"));
    let value = report.to_json();
    assert_eq!(value["ok"], serde_json::json!(true));
    std::fs::remove_file(&path).ok();
}

#[test]
fn not_a_zip_reports_first_issue() {
    // Upstream TestValidate::test_not_a_zip.
    let path = tmp_path("bad");
    std::fs::write(&path, b"this is not a zip file").expect("write bad");
    let report = validate(&path);
    assert!(!report.ok);
    assert!(!report.issues.is_empty());
    assert_eq!(report.issues[0].code, "not-a-zip");
    assert_eq!(report.issues[0].severity.as_str(), "error");
    let value = report.to_json();
    assert_eq!(value["ok"], serde_json::json!(false));
    assert_eq!(value["issues"][0]["code"], serde_json::json!("not-a-zip"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn missing_document_reports_missing_part() {
    // Upstream required-parts gate: `[Content_Types].xml` present, document absent.
    let path = tmp_path("missing");
    let mut entries: HashMap<String, Vec<u8>> = HashMap::new();
    entries.insert("[Content_Types].xml".to_string(), content_types());
    write_zip(&path, &entries);
    let (ok, codes, _) = codes(&path);
    assert!(!ok);
    assert!(codes.contains(&"missing-part".to_string()));
    let report = validate(&path);
    let detail = report
        .issues
        .iter()
        .find(|i| i.code == "missing-part")
        .expect("missing-part detail")
        .detail
        .clone();
    assert!(detail.contains("word/document.xml"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn dangling_relationship_is_error() {
    // Every `.rels` target resolves; a dangling target is `dangling-rel`.
    let path = tmp_path("dangling");
    let mut entries = healthy_entries(HashMap::new());
    entries.insert(
        "word/_rels/document.xml.rels".to_string(),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{PR}"><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/gone.png"/></Relationships>"#
        )
        .into_bytes(),
    );
    write_zip(&path, &entries);
    let (ok, codes, _) = codes(&path);
    assert!(!ok);
    assert!(codes.contains(&"dangling-rel".to_string()));
    let report = validate(&path);
    let detail = report
        .issues
        .iter()
        .find(|i| i.code == "dangling-rel")
        .unwrap()
        .detail
        .clone();
    assert!(detail.contains("rId9"));
    assert!(detail.contains("media/gone.png"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn unresolved_embed_reference_is_error() {
    // `r:embed` without a matching `word` relationship id fails.
    let path = tmp_path("unresolved");
    let mut entries = healthy_entries(HashMap::new());
    entries.insert(
        "word/document.xml".to_string(),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}" xmlns:r="{R}"><w:body><w:p><w:r><w:drawing r:embed="rId99"><w:t>x</w:t></w:drawing></w:r></w:p></w:body></w:document>"#
        )
        .into_bytes(),
    );
    write_zip(&path, &entries);
    let (ok, codes, _) = codes(&path);
    assert!(!ok);
    assert!(codes.contains(&"unresolved-reference".to_string()));
    let report = validate(&path);
    let detail = report
        .issues
        .iter()
        .find(|i| i.code == "unresolved-reference")
        .unwrap()
        .detail
        .clone();
    assert!(detail.contains("rId99"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn empty_image_is_error() {
    // Upstream TestValidate::test_dangling_rel_and_empty_image.
    let path = tmp_path("emptyimg");
    let mut extra: HashMap<String, Vec<u8>> = HashMap::new();
    extra.insert("word/media/empty.png".to_string(), Vec::new());
    write_zip(&path, &healthy_entries(extra));
    let (ok, codes, _) = codes(&path);
    assert!(!ok);
    assert!(codes.contains(&"empty-image".to_string()));
    let report = validate(&path);
    let issue = report
        .issues
        .iter()
        .find(|i| i.code == "empty-image")
        .unwrap();
    assert_eq!(issue.severity.as_str(), "error");
    assert_eq!(issue.detail, "word/media/empty.png");
    std::fs::remove_file(&path).ok();
}

#[test]
fn unknown_image_magic_is_warning_and_stays_ok() {
    // Warnings do not fail validation: exit 0 upstream.
    let path = tmp_path("weirdimg");
    let mut extra: HashMap<String, Vec<u8>> = HashMap::new();
    extra.insert("word/media/blob.bin".to_string(), b"NOTANIMAGE".to_vec());
    write_zip(&path, &healthy_entries(extra));
    let report = validate(&path);
    assert!(report.ok);
    let issue = report
        .issues
        .iter()
        .find(|i| i.code == "unknown-image-format")
        .expect("warning present");
    assert_eq!(issue.severity.as_str(), "warning");
    assert!(issue.detail.contains("word/media/blob.bin"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn missing_style_is_error() {
    // Upstream TestValidate::test_missing_style.
    let path = tmp_path("badstyle");
    let mut entries = healthy_entries(HashMap::new());
    entries.insert(
        "word/document.xml".to_string(),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}" xmlns:r="{R}"><w:body><w:p><w:pPr><w:pStyle w:val="GhostStyle"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#
        )
        .into_bytes(),
    );
    write_zip(&path, &entries);
    let (ok, codes, _) = codes(&path);
    assert!(!ok);
    assert!(codes.contains(&"missing-style".to_string()));
    let report = validate(&path);
    let detail = report
        .issues
        .iter()
        .find(|i| i.code == "missing-style")
        .unwrap()
        .detail
        .clone();
    assert!(detail.contains("GhostStyle"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn malformed_rels_reports_bad_rels_xml() {
    let path = tmp_path("badrels");
    let mut entries = healthy_entries(HashMap::new());
    entries.insert(
        "word/_rels/document.xml.rels".to_string(),
        b"<Relationships><unclosed>".to_vec(),
    );
    write_zip(&path, &entries);
    let (ok, codes, _) = codes(&path);
    assert!(!ok);
    assert!(codes.contains(&"bad-rels-xml".to_string()));
    std::fs::remove_file(&path).ok();
}

#[test]
fn rel_target_matches_posix_join_normpath() {
    // Port of upstream `_rel_target` path math.
    assert_eq!(
        rel_target("word/x", "media/image1.png"),
        "word/media/image1.png"
    );
    assert_eq!(rel_target("x", "word/document.xml"), "word/document.xml");
    assert_eq!(
        rel_target("word/x", "../word/other.xml"),
        "word/other.xml"
    );
    assert_eq!(
        rel_target("word/x", "/word/abs.xml"),
        "word/abs.xml"
    );
}

#[test]
fn image_magic_accepts_all_upstream_prefixes() {
    assert!(is_supported_image(b"\x89PNG\r\n\x1a\nrest"));
    assert!(is_supported_image(b"\xff\xd8\xffrest"));
    assert!(is_supported_image(b"GIF87arest"));
    assert!(is_supported_image(b"GIF89arest"));
    assert!(is_supported_image(b"BMrest"));
    assert!(is_supported_image(b"II*\x00rest"));
    assert!(is_supported_image(b"MM\x00*rest"));
    assert!(is_supported_image(b"\x01\x00\x00\x00rest"));
    assert!(is_supported_image(b"\xd7\xcd\xc6\x9arest"));
    assert!(is_supported_image(b"\x01\x00\x09\x00rest"));
    assert!(is_supported_image(b"<?xml rest"));
    assert!(is_supported_image(b"<svg rest"));
    assert!(!is_supported_image(b""));
    assert!(!is_supported_image(b"NOTANIMAGE"));
}
