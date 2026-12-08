//! Parity oracles for `skills/productivity/microsoft-office/scripts/docx_template.py`
//! @ a6d60ed (70 LOC) plus the `docx_common.replace_in_paragraph` /
//! `iter_all_paragraphs` helpers it uses.
//!
//! Upstream pins are `skills/productivity/microsoft-office/tests/test_docx_skill.py`
//! (`TestTemplate::test_fill_everywhere_non_ascii`,
//! `TestTemplate::test_strict_fails_on_unfilled`). Fixtures are built in
//! memory with `zip` only: no `python-docx`, no live services.
//! Tier: `unit`.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use hermes_tools::docx_template::{
    fill_docx_bytes, fill_docx_files, fill_text, fill_xml_part, is_template_part, parse_values_json,
    remaining_tokens, remaining_tokens_in_part, token_names_in, variant_literals_for,
};

const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const NON_ASCII: &str = "Фамилия — ‘test’";

fn doc_wrap(inner: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{NS_W}\"><w:body>{inner}</w:body></w:document>"
    )
}

fn hdr_wrap(inner: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<w:hdr xmlns:w=\"{NS_W}\">{inner}</w:hdr>")
}

fn foot_wrap(inner: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<w:ftr xmlns:w=\"{NS_W}\">{inner}</w:ftr>")
}

fn para(runs: &str) -> String {
    format!("<w:p>{runs}</w:p>")
}

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn build_docx(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in parts {
        writer.start_file(*name, opts).unwrap();
        writer.write_all(body.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn read_part(docx: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
    let mut file = archive.by_name(name).unwrap();
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).unwrap();
    String::from_utf8(buf).unwrap()
}

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

/// Upstream `TestTemplate::test_fill_everywhere_non_ascii`: tokens in the
/// body (one split across runs), a table with a spaced variant, a nested
/// table, a header and a footer.
fn template_everywhere() -> Vec<u8> {
    let body = format!(
        "{}{}{}",
        para(&format!("{}<w:r><w:t>me}}, hello.</w:t></w:r>", run("Dear {{na"))),
        para(&run("Unfilled: {{missing}}")),
        format!(
            "<w:tbl><w:tr>\
             <w:tc><w:p><w:r><w:t>{{{{name}}}}</w:t></w:r></w:p></w:tc>\
             <w:tc><w:p><w:r><w:t>{{{{ date }}}}</w:t></w:r></w:p>\
             <w:tbl><w:tr><w:tc><w:p><w:r><w:t>{{{{deep}}}}</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
             </w:tc></w:tr></w:tbl>"
        ),
    );
    let document = doc_wrap(&body);
    let header = hdr_wrap(&para(&run("H: {{name}}")));
    let footer = foot_wrap(&para(&run("F: {{date}}")));
    build_docx(&[
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", document.as_str()),
        ("word/header1.xml", header.as_str()),
        ("word/footer1.xml", footer.as_str()),
    ])
}

#[test]
fn fill_everywhere_non_ascii() {
    let template = template_everywhere();
    let vals = values(&[("name", NON_ASCII), ("date", "2026-08-08"), ("deep", "D")]);
    let (out, outcome) = fill_docx_bytes(&template, &vals, false).unwrap();
    assert!(outcome.ok);
    assert_eq!(outcome.unfilled_tokens, vec!["missing".to_string()]);
    assert_eq!(outcome.filled.get("name"), Some(&3));
    assert_eq!(outcome.filled.get("date"), Some(&2));
    assert_eq!(outcome.filled.get("deep"), Some(&1));

    let doc = read_part(&out, "word/document.xml");
    assert!(doc.contains(NON_ASCII));
    assert!(doc.contains("2026-08-08"));
    assert!(doc.contains(">D<"));
    assert!(doc.contains("{{missing}}"));
    assert!(!doc.contains("{{name}}"));
    assert!(!doc.contains("{{date}}"));
    assert!(!doc.contains("{{deep}}"));
    // Split-run token collapsed into the first run: one text node holds it.
    assert!(doc.contains(&format!("Dear {NON_ASCII}, hello.")));
    assert_eq!(read_part(&out, "word/header1.xml").matches(NON_ASCII).count(), 1);
    assert!(read_part(&out, "word/footer1.xml").contains("F: 2026-08-08"));
}

#[test]
fn run_formatting_survives_replacement() {
    let xml = doc_wrap(&para(&format!(
        "<w:r><w:rPr><w:b/></w:rPr><w:t>{{{{boldbit}}}}</w:t></w:r>"
    )));
    let mut filled = BTreeMap::new();
    let out = fill_xml_part(&xml, &values(&[("boldbit", "REPLACED")]), &mut filled);
    assert_eq!(filled.get("boldbit"), Some(&1));
    assert!(out.contains("<w:b/>"));
    assert!(out.contains(">REPLACED<"));
}

#[test]
fn strict_reports_unfilled_but_still_writes() {
    let document = doc_wrap(&para(&run("{{gone}}")));
    let template = build_docx(&[
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", document.as_str()),
    ]);
    let (out, outcome) = fill_docx_bytes(&template, &BTreeMap::new(), true).unwrap();
    assert!(!outcome.ok);
    assert_eq!(outcome.unfilled_tokens, vec!["gone".to_string()]);
    // Upstream saves before returning 1; the file still exists with the
    // token in place.
    assert!(read_part(&out, "word/document.xml").contains("{{gone}}"));
}

#[test]
fn non_strict_ok_with_unfilled() {
    let document = doc_wrap(&para(&run("{{gone}}")));
    let template = build_docx(&[
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", document.as_str()),
    ]);
    let (_, outcome) = fill_docx_bytes(&template, &BTreeMap::new(), false).unwrap();
    assert!(outcome.ok);
    assert_eq!(outcome.unfilled_tokens, vec!["gone".to_string()]);
}

#[test]
fn values_json_stringifies_scalars_python_style() {
    let parsed = parse_values_json(r#"{"s":"x","n":3,"t":true,"f":false,"z":null}"#).unwrap();
    assert_eq!(parsed.get("s").map(String::as_str), Some("x"));
    assert_eq!(parsed.get("n").map(String::as_str), Some("3"));
    assert_eq!(parsed.get("t").map(String::as_str), Some("True"));
    assert_eq!(parsed.get("f").map(String::as_str), Some("False"));
    assert_eq!(parsed.get("z").map(String::as_str), Some("None"));
}

#[test]
fn values_json_rejects_non_object_and_nested() {
    assert!(parse_values_json("[1]").is_err());
    assert!(parse_values_json(r#"{"a":{"b":1}}"#).is_err());
    assert!(parse_values_json("not json").is_err());
}

#[test]
fn fill_text_unit_semantics() {
    let (out, filled) = fill_text("a {{ name }} and {{name}}!", &values(&[("name", "N")]));
    assert_eq!(out, "a N and N!");
    assert_eq!(filled.get("name"), Some(&2));
    let (out, filled) = fill_text("keep {{missing}}", &values(&[("name", "N")]));
    assert_eq!(out, "keep {{missing}}");
    assert!(filled.is_empty());
}

#[test]
fn token_names_reject_bad_shapes() {
    assert!(token_names_in("{{not a token}}").is_empty());
    assert!(token_names_in("{{}}").is_empty());
    assert_eq!(
        token_names_in("{{a-b.c_d}}"),
        vec!["a-b.c_d".to_string()]
    );
    assert_eq!(
        variant_literals_for("{{date}} and {{ date }}", "date"),
        vec!["{{ date }}".to_string(), "{{date}}".to_string()]
    );
}

#[test]
fn value_xml_chars_are_escaped() {
    let document = doc_wrap(&para(&run("{{v}}")));
    let template = build_docx(&[
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", document.as_str()),
    ]);
    let (out, outcome) = fill_docx_bytes(&template, &values(&[("v", "a&b<c>d")]), false).unwrap();
    assert!(outcome.ok);
    let doc = read_part(&out, "word/document.xml");
    assert!(doc.contains("a&amp;b&lt;c&gt;d"));
    assert!(remaining_tokens_in_part(&doc).is_empty());
}

#[test]
fn non_template_parts_are_untouched() {
    let styles = "<w:styles xmlns:w=\"http://x\">{{name}}</w:styles>";
    let document = doc_wrap(&para(&run("{{name}}")));
    let template = build_docx(&[
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", document.as_str()),
        ("word/styles.xml", styles),
    ]);
    let (out, _) = fill_docx_bytes(&template, &values(&[("name", "N")]), false).unwrap();
    assert_eq!(read_part(&out, "word/styles.xml"), styles);
}

#[test]
fn template_part_routing() {
    assert!(is_template_part("word/document.xml"));
    assert!(is_template_part("word/header1.xml"));
    assert!(is_template_part("word/headerEven.xml"));
    assert!(is_template_part("word/footer2.xml"));
    assert!(!is_template_part("word/styles.xml"));
    assert!(!is_template_part("word/media/image1.png"));
}

#[test]
fn errors_on_bad_inputs() {
    assert!(fill_docx_bytes(b"this is not a zip", &BTreeMap::new(), false).is_err());
    let no_doc = build_docx(&[("[Content_Types].xml", "<Types/>")]);
    let err = fill_docx_bytes(&no_doc, &BTreeMap::new(), false).unwrap_err();
    assert!(err.to_string().contains("word/document.xml"));
    let bad_xml = build_docx(&[
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", "<w:document>unclosed"),
    ]);
    assert!(fill_docx_bytes(&bad_xml, &BTreeMap::new(), false).is_err());
}

#[test]
fn remaining_tokens_sorted_and_deduped() {
    assert_eq!(
        remaining_tokens("{{b}} {{a}} {{b}}"),
        vec!["a".to_string(), "b".to_string()]
    );
}

#[test]
fn fill_files_roundtrip_is_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let template_path = dir.path().join("tpl.docx");
    let out_path = dir.path().join("sub").join("filled.docx");
    std::fs::write(&template_path, template_everywhere()).unwrap();
    let vals = values(&[("name", NON_ASCII), ("date", "2026-08-08"), ("deep", "D")]);
    let outcome = fill_docx_files(&template_path, &vals, &out_path, false).unwrap();
    assert!(outcome.ok);
    assert!(out_path.exists());
    assert!(!dir.path().join("sub").join("filled.docx.tmp").exists());
    let bytes = std::fs::read(&out_path).unwrap();
    assert!(read_part(&bytes, "word/document.xml").contains(NON_ASCII));
}
