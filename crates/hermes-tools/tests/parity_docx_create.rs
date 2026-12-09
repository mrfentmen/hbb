//! Parity oracles for `.docx` creation, mirroring upstream
//! skills/productivity/microsoft-office/tests/test_docx_skill.py @ a6d60ed
//! (`TestCreateAndRead` text/structure/styles/page-setup cases plus the
//! `TestFields` toc-and-footer-in-create-spec case).
//!
//! The oracles drive `docx_create.py` as a subprocess and re-read outputs
//! with python-docx; here the same spec shapes drive [`create_docx`]/
//! [`build_docx`] directly and the same bytes are asserted on the raw OOXML
//! parts (`word/document.xml`, `word/styles.xml`, `word/header1.xml`,
//! `word/footer1.xml`, `word/media/*`). Tier: `unit`.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hermes_tools::docx_create::{build_docx, create_docx, mm_to_emu, mm_to_twips, parse_spec};

/// 1x1 transparent PNG (valid IHDR 1x1, stdlib-generated upstream equivalent).
const TINY_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
    0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 8, 153, 99, 248, 15, 4, 0, 9, 251,
    3, 253, 160, 59, 44, 82, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn tmp(name: &str) -> PathBuf {
    static CTR: AtomicU64 = AtomicU64::new(0);
    let n = CTR.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("docx_create_{n}_{name}"))
}

fn write_tiny_png(path: &Path) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).expect("mkdir");
        }
    }
    std::fs::write(path, TINY_PNG).expect("write png");
}

fn zip_parts(docx: &Path) -> HashMap<String, Vec<u8>> {
    let file = std::fs::File::open(docx).expect("open docx");
    let mut zf = zip::ZipArchive::new(file).expect("valid zip");
    let mut out = HashMap::new();
    for i in 0..zf.len() {
        let mut entry = zf.by_index(i).expect("zip entry");
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("read entry");
        out.insert(entry.name().to_string(), bytes);
    }
    out
}

fn part_text(parts: &HashMap<String, Vec<u8>>, name: &str) -> String {
    let bytes = parts.get(name).unwrap_or_else(|| panic!("missing part {name}"));
    String::from_utf8(bytes.clone()).expect("xml utf-8")
}

/// Upstream `created` fixture: every create feature in one spec.
fn full_spec(png: &Path) -> serde_json::Value {
    serde_json::json!({
        "page": {"width_mm": 210, "height_mm": 297,
                 "margins_mm": {"top": 25, "bottom": 25, "left": 20, "right": 20}},
        "header": "Report header",
        "footer": "Page footer",
        "styles": [{"name": "FancyNote", "base": "Normal", "font": "Arial",
                    "size_pt": 11, "italic": true, "color": "1F4E79"}],
        "blocks": [
            {"type": "heading", "text": "Main Title", "level": 1},
            {"type": "heading", "text": "Section One", "level": 2},
            {"type": "paragraph", "runs": [
                {"text": "plain "},
                {"text": "boldbit", "bold": true},
                {"text": " italicbit", "italic": true},
                {"text": " underbit", "underline": true}]},
            {"type": "paragraph", "text": "Styled note.", "style": "FancyNote"},
            {"type": "bullet_list", "items": ["alpha", "beta"]},
            {"type": "numbered_list", "items": ["first", "second"]},
            {"type": "table", "header": ["Name", "Qty"],
             "rows": [["Widget", "3"], ["Gadget", "5"]],
             "style": "Table Grid", "header_bold": true},
            {"type": "image", "path": png.to_string_lossy(), "width_mm": 30},
            {"type": "page_break"},
            {"type": "paragraph", "text": "After the break."}
        ]
    })
}

fn created_docx(dir: &Path) -> (PathBuf, HashMap<String, Vec<u8>>) {
    let png = dir.join("pic.png");
    write_tiny_png(&png);
    let spec_path = dir.join("spec.json");
    std::fs::write(&spec_path, full_spec(&png).to_string()).expect("write spec");
    let out = dir.join("created.docx");
    let summary = create_docx(&spec_path, &out).expect("create");
    assert_eq!(summary.blocks, 10);
    assert!(out.exists());
    let parts = zip_parts(&out);
    (out, parts)
}

#[test]
fn text_roundtrip() {
    let dir = tmp("full");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_docx(&dir);
    let doc = part_text(&parts, "word/document.xml");
    for expected in [
        "Main Title",
        "plain ",
        "boldbit",
        "italicbit",
        "underbit",
        "Styled note.",
        "alpha",
        "second",
        "After the break.",
    ] {
        assert!(doc.contains(expected), "document misses {expected}");
    }
    assert!(doc.contains("Widget") && doc.contains("Gadget"));
    let header = part_text(&parts, "word/header1.xml");
    assert!(header.contains("Report header"));
    let footer = part_text(&parts, "word/footer1.xml");
    assert!(footer.contains("Page footer"));
}

#[test]
fn run_formatting_persisted() {
    let dir = tmp("runs");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_docx(&dir);
    let doc = part_text(&parts, "word/document.xml");
    assert!(doc.contains("<w:b/>"), "bold run keeps w:b");
    assert!(doc.contains("<w:i/>"), "italic run keeps w:i");
    assert!(doc.contains("<w:u w:val=\"single\"/>"), "underline run keeps w:u");
}

#[test]
fn structure_outline_lists_and_table() {
    let dir = tmp("struct");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_docx(&dir);
    let doc = part_text(&parts, "word/document.xml");
    assert!(doc.contains("<w:pStyle w:val=\"Heading1\"/>"));
    assert!(doc.contains("<w:pStyle w:val=\"Heading2\"/>"));
    assert!(doc.contains("<w:pStyle w:val=\"ListBullet\"/>"));
    assert!(doc.contains("<w:numId w:val=\"1\"/>"));
    assert!(doc.contains("<w:pStyle w:val=\"ListNumber\"/>"));
    assert!(doc.contains("<w:numId w:val=\"2\"/>"));
    assert!(doc.contains("<w:tblStyle w:val=\"TableGrid\"/>"));
    // Header row + 2 data rows = 3 w:tr elements, 2 columns each.
    assert_eq!(doc.matches("<w:tr>").count(), 3);
    assert!(doc.contains("<w:t xml:space=\"preserve\">Name</w:t>"));
}

#[test]
fn styles_used() {
    let dir = tmp("styles");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_docx(&dir);
    let styles = part_text(&parts, "word/styles.xml");
    for name in ["Heading 1", "FancyNote", "List Bullet", "List Number", "Table Grid"] {
        assert!(styles.contains(format!("<w:name w:val=\"{name}\"").as_str()), "style {name}");
    }
    assert!(styles.contains("<w:color w:val=\"1F4E79\"/>"));
    assert!(styles.contains("<w:i/>"), "FancyNote italic");
    assert!(styles.contains("<w:rFonts w:ascii=\"Arial\""), "FancyNote font");
}

#[test]
fn page_setup() {
    let dir = tmp("page");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_docx(&dir);
    let doc = part_text(&parts, "word/document.xml");
    // 210mm -> 11906 twips; 25mm -> 1417 twips (round-trips to 210/25 like upstream).
    assert_eq!(mm_to_twips(210.0), 11906);
    assert_eq!(mm_to_twips(25.0), 1417);
    assert!(doc.contains("w:w=\"11906\""), "page width {doc}");
    assert!(doc.contains("w:top=\"1417\""), "top margin");
}

#[test]
fn image_embedded_with_mm_width() {
    let dir = tmp("img");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_docx(&dir);
    let media: Vec<&String> = parts.keys().filter(|k| k.starts_with("word/media/")).collect();
    assert_eq!(media.len(), 1);
    let bytes = &parts[media[0]];
    assert_eq!(&bytes[0..8], &TINY_PNG[0..8], "embedded PNG magic");
    let doc = part_text(&parts, "word/document.xml");
    assert_eq!(mm_to_emu(30.0), 1_080_000);
    assert!(doc.contains("cx=\"1080000\""), "30mm extent");
}

#[test]
fn page_break_emitted() {
    let dir = tmp("br");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_docx(&dir);
    let doc = part_text(&parts, "word/document.xml");
    assert!(doc.contains("<w:br w:type=\"page\"/>"));
}

#[test]
fn unknown_block_type_fails() {
    let spec = serde_json::json!({"blocks": [{"type": "bogus"}]});
    let parsed = parse_spec(&spec).expect("shape parses");
    let err = build_docx(&parsed).expect_err("unknown block must fail");
    assert!(err.to_string().contains("unknown block type: bogus"));
}

#[test]
fn missing_image_fails() {
    let spec = serde_json::json!({
        "blocks": [{"type": "image", "path": "/no/such/pic.png", "width_mm": 10}]
    });
    let parsed = parse_spec(&spec).expect("shape parses");
    assert!(build_docx(&parsed).is_err(), "missing image must fail, not embed");
}

#[test]
fn invalid_color_fails() {
    let spec = serde_json::json!({
        "styles": [{"name": "Bad", "color": "red"}],
        "blocks": []
    });
    assert!(parse_spec(&spec).is_err(), "bad color must fail like RGBColor.from_string");
}

#[test]
fn table_header_bold_defaults_true_and_opts_out() {
    let mk = |header_bold: Option<bool>| {
        let mut block = serde_json::json!({
            "type": "table", "header": ["H"], "rows": [["v"]]
        });
        if let Some(hb) = header_bold {
            block["header_bold"] = hb.into();
        }
        let spec = serde_json::json!({"blocks": [block]});
        let parsed = parse_spec(&spec).expect("parses");
        build_docx(&parsed).expect("builds")
    };
    let zipped = |bytes: Vec<u8>| {
        let mut zf = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
        let mut doc = String::new();
        zf.by_name("word/document.xml").expect("doc part").read_to_string(&mut doc).unwrap();
        doc
    };
    assert!(zipped(mk(None)).contains("<w:b/>"), "default header_bold is true");
    assert!(!zipped(mk(Some(false))).contains("<w:b/>"), "header_bold false opts out");
}

#[test]
fn paragraph_text_shortcut_is_one_plain_run() {
    let spec = serde_json::json!({"blocks": [{"type": "paragraph", "text": "solo"}]});
    let parsed = parse_spec(&spec).expect("parses");
    let bytes = build_docx(&parsed).expect("builds");
    let mut zf = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut doc = String::new();
    zf.by_name("word/document.xml").expect("doc part").read_to_string(&mut doc).unwrap();
    assert!(doc.contains("<w:t xml:space=\"preserve\">solo</w:t>"));
    assert!(!doc.contains("<w:b/>") && !doc.contains("<w:i/>"));
}

#[test]
fn toc_and_footer_page_numbers_in_create_spec() {
    // Mirrors upstream TestFields::test_toc_and_footer_in_create_spec.
    let dir = tmp("fields");
    std::fs::create_dir_all(&dir).unwrap();
    let spec = serde_json::json!({
        "footer_page_numbers": true,
        "blocks": [
            {"type": "toc"},
            {"type": "heading", "text": "Chapter", "level": 1}
        ]
    });
    let spec_path = dir.join("fspec.json");
    std::fs::write(&spec_path, spec.to_string()).expect("spec");
    let out = dir.join("fcreate.docx");
    let summary = create_docx(&spec_path, &out).expect("create");
    assert_eq!(summary.blocks, 2);
    let parts = zip_parts(&out);
    let doc = part_text(&parts, "word/document.xml");
    assert!(doc.contains("TOC \\o"), "TOC field instruction");
    assert!(doc.contains("fldChar"), "complex field runs");
    let footers: String = parts
        .keys()
        .filter(|k| k.starts_with("word/footer"))
        .map(|k| part_text(&parts, k))
        .collect();
    assert!(footers.contains("PAGE") && footers.contains("NUMPAGES"));
}
