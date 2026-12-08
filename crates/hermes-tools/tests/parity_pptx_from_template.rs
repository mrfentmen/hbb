//! Parity oracles for `skills/productivity/microsoft-office/scripts/pptx_from_template.py`
//! @ a6d60ed (88 LOC) plus the `pptx_edit.replace_text` and
//! `pptx_create.add_bullets` / `set_slide_title` helpers it uses.
//!
//! Upstream pins are `skills/productivity/microsoft-office/tests/test_powerpoint_skill.py`
//! (`test_template_fill_non_ascii`, `test_template_add_slides`,
//! `test_template_add_blank_slide_keeps_explicit_title`): non-ASCII token
//! fill across slides, tables and notes, then appending slides from the
//! template's own layouts by index. Fixtures are built in memory with `zip`
//! only: no `python-pptx`, no live services.
//! Tier: `unit`.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use hermes_tools::pptx_from_template::{
    append_slides_bytes, fill_pptx_bytes, is_fillable_part, layout_names_in_package,
    make_notes_xml, make_slide_xml, parse_add_slides_json, parse_values_json,
    part_joined_text, resolve_layout_index, success_json, token_literal, AddSlidesSpec,
    BulletItem, LayoutRef, SlideSpec,
};

const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NON_ASCII: &str = "Z\u{fc}rich \u{2014} \u{2018}Bericht\u{2019}";

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn para_single(text: &str) -> String {
    format!(
        "<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t xml:space=\"preserve\">{text}</a:t></a:r>\
<a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p>"
    )
}

fn shape_with_paras(name: &str, paras: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"{name}\"/>\
<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr/></p:nvSpPr>\
<p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp>"
    )
}

fn slide_doc(shapes: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:sld xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\">\
<p:cSld><p:spTree>\
<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>\
{shapes}</p:spTree></p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
    )
}

fn table_cell(text: &str) -> String {
    format!(
        "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{}</a:txBody>\
<a:tcPr/><a:tcStyle/></a:tc>",
        para_single(text)
    )
}

fn notes_doc(text: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:notes xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\">\
<p:cSld><p:spTree>\
<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>\
{}",
        shape_with_paras("Notes", &para_single(text))
    ) + "</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
}

fn layout_doc(name: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:sldLayout xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\" preserve=\"1\">\
<p:cSld name=\"{name}\"><p:spTree>\
<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>\
</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"
    )
}

fn presentation_doc() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:presentation xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\">\
<p:sldIdLst><p:sldId id=\"256\" r:id=\"rId1\"/><p:sldId id=\"257\" r:id=\"rId2\"/></p:sldIdLst>\
<p:sldLayoutIdLst><p:sldLayoutId id=\"1\" r:id=\"rIdL1\"/><p:sldLayoutId id=\"2\" r:id=\"rIdL2\"/></p:sldLayoutIdLst>\
<p:sldSz cx=\"12192000\" cy=\"6858000\"/></p:presentation>"
    )
}

fn presentation_rels() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide1.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide2.xml\"/>\
<Relationship Id=\"rIdL1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"slideLayouts/slideLayout1.xml\"/>\
<Relationship Id=\"rIdL2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"slideLayouts/slideLayout2.xml\"/>\
</Relationships>"
        .to_string()
}

fn content_types() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>\
<Override PartName=\"/ppt/slides/slide1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>\
<Override PartName=\"/ppt/slides/slide2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>\
<Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>\
<Override PartName=\"/ppt/slideLayouts/slideLayout2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>\
<Override PartName=\"/ppt/notesSlides/notesSlide1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>\
</Types>"
        .to_string()
}

fn slide_rels(layout: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"{layout}\"/>\
</Relationships>"
    )
}

/// Template mirroring the upstream `test_template_fill_non_ascii` shape:
/// slide 1 title `{{city}} report` + subtitle, notes `Deck for {{city}}.`,
/// slide 2 table cell `{{city}}`.
fn template_pptx() -> Vec<u8> {
    let slide1 = slide_doc(&format!(
        "{}{}",
        shape_with_paras("Title", &para_single("{{city}} report")),
        shape_with_paras("Subtitle", &para_single("Prepared by {{author}}")),
    ));
    let slide2 = slide_doc(&format!(
        "<a:tbl><a:tblPr/><a:tblGrid><a:gridCol w=\"100\"/><a:gridCol w=\"100\"/></a:tblGrid>\
<a:tr><a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{}</a:txBody><a:tcPr/><a:tcStyle/></a:tc>{}</a:tr></a:tbl>",
        para_single("Site"),
        table_cell("{{city}}"),
    ));
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut add = |name: &str, body: &str| {
            zip.start_file(name, opts).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        };
        add("[Content_Types].xml", &content_types());
        add(
            "_rels/.rels",
            "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/>\
</Relationships>",
        );
        add("ppt/presentation.xml", &presentation_doc());
        add("ppt/_rels/presentation.xml.rels", &presentation_rels());
        add("ppt/slideLayouts/slideLayout1.xml", &layout_doc("Title Slide"));
        add(
            "ppt/slideLayouts/slideLayout2.xml",
            &layout_doc("Title and Content"),
        );
        add("ppt/slides/slide1.xml", &slide1);
        add("ppt/slides/slide2.xml", &slide2);
        add(
            "ppt/slides/_rels/slide1.xml.rels",
            &slide_rels("../slideLayouts/slideLayout1.xml"),
        );
        add(
            "ppt/slides/_rels/slide2.xml.rels",
            &slide_rels("../slideLayouts/slideLayout2.xml"),
        );
        add(
            "ppt/notesSlides/notesSlide1.xml",
            &notes_doc("Deck for {{city}}."),
        );
        zip.finish().unwrap();
    }
    buf.into_inner()
}

fn read_part(pptx: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(pptx)).unwrap();
    let mut file = archive.by_name(name).unwrap();
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).unwrap();
    String::from_utf8(buf).unwrap()
}

fn part_names(pptx: &[u8]) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(pptx)).unwrap();
    archive.file_names().map(|s| s.to_string()).collect()
}

fn slide_count(pptx: &[u8]) -> usize {
    part_names(pptx)
        .iter()
        .filter(|n| {
            n.starts_with("ppt/slides/slide")
                && n.ends_with(".xml")
                && !n.contains("/_rels/")
        })
        .count()
}

#[test]
fn token_literal_is_exact_double_braces() {
    assert_eq!(token_literal("city"), "{{city}}");
    assert_eq!(token_literal("a-b.c_d"), "{{a-b.c_d}}");
}

#[test]
fn fill_non_ascii_across_slides_tables_notes() {
    // Upstream test_template_fill_non_ascii: 2 title tokens + notes + table.
    let template = template_pptx();
    let vals = values(&[("city", NON_ASCII), ("author", "Beispiel GmbH")]);
    let (out, filled) = fill_pptx_bytes(&template, &vals).unwrap();
    assert_eq!(filled, 4);
    let slide1 = read_part(&out, "ppt/slides/slide1.xml");
    assert!(slide1.contains(&format!("{NON_ASCII} report")));
    assert!(slide1.contains("Prepared by Beispiel GmbH"));
    assert!(!slide1.contains("{{city}}"));
    assert!(!slide1.contains("{{author}}"));
    let slide2 = read_part(&out, "ppt/slides/slide2.xml");
    assert!(slide2.contains(NON_ASCII));
    assert!(!slide2.contains("{{city}}"));
    let notes = read_part(&out, "ppt/notesSlides/notesSlide1.xml");
    assert!(notes.contains(&format!("Deck for {NON_ASCII}.")));
    // Layouts never carry tokens.
    assert!(read_part(&out, "ppt/slideLayouts/slideLayout1.xml").contains("Title Slide"));
}

#[test]
fn fill_is_noop_without_values() {
    let template = template_pptx();
    let (out, filled) = fill_pptx_bytes(&template, &BTreeMap::new()).unwrap();
    assert_eq!(filled, 0);
    assert!(read_part(&out, "ppt/slides/slide1.xml").contains("{{city}}"));
}

#[test]
fn split_run_token_collapses_into_first_run() {
    // PowerPoint spell-check split: same token across two <a:t> nodes.
    let slide = slide_doc(&shape_with_paras(
        "Title",
        "<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>{{ci</a:t></a:r>\
<a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>ty}} report</a:t></a:r>\
<a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p>",
    ));
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut add = |name: &str, body: &str| {
            zip.start_file(name, opts).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        };
        add("[Content_Types].xml", &content_types());
        add(
            "_rels/.rels",
            "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/>\
</Relationships>",
        );
        add("ppt/presentation.xml", &presentation_doc());
        add("ppt/_rels/presentation.xml.rels", &presentation_rels());
        add("ppt/slideLayouts/slideLayout1.xml", &layout_doc("Title Slide"));
        add(
            "ppt/slideLayouts/slideLayout2.xml",
            &layout_doc("Title and Content"),
        );
        add("ppt/slides/slide1.xml", &slide);
        add("ppt/slides/slide2.xml", &slide_doc(""));
        add(
            "ppt/slides/_rels/slide1.xml.rels",
            &slide_rels("../slideLayouts/slideLayout1.xml"),
        );
        add(
            "ppt/slides/_rels/slide2.xml.rels",
            &slide_rels("../slideLayouts/slideLayout2.xml"),
        );
        add("ppt/notesSlides/notesSlide1.xml", &notes_doc("plain"));
        zip.finish().unwrap();
    }
    let template = buf.into_inner();
    let (out, filled) = fill_pptx_bytes(&template, &values(&[("city", NON_ASCII)])).unwrap();
    assert_eq!(filled, 1);
    let filled_slide = read_part(&out, "ppt/slides/slide1.xml");
    assert!(filled_slide.contains(&format!("{NON_ASCII} report")));
    assert!(!filled_slide.contains("{{ci"));
    // Formatting of the first run survives.
    assert!(filled_slide.contains("lang=\"en-US\""));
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
fn add_slides_spec_parses_layout_title_bullets_notes() {
    let spec = parse_add_slides_json(
        r#"{"slides": [{"layout": 1, "title": "Appended", "bullets": ["from layout"], "notes": "appended slide"}]}"#,
    )
    .unwrap();
    assert_eq!(spec.slides.len(), 1);
    assert_eq!(spec.slides[0].layout, LayoutRef::Index(1));
    assert_eq!(spec.slides[0].title.as_deref(), Some("Appended"));
    assert_eq!(
        spec.slides[0].bullets,
        vec![BulletItem {
            text: "from layout".to_string(),
            level: 0
        }]
    );
    assert_eq!(spec.slides[0].notes.as_deref(), Some("appended slide"));

    let named = parse_add_slides_json(
        r#"{"slides": [{"layout": "Title and Content", "title": "T", "bullets": [{"text": "b", "level": 1}]}]}"#,
    )
    .unwrap();
    assert_eq!(
        named.slides[0].layout,
        LayoutRef::Name("Title and Content".to_string())
    );
    assert_eq!(
        named.slides[0].bullets,
        vec![BulletItem {
            text: "b".to_string(),
            level: 1
        }]
    );
}

#[test]
fn layout_names_resolve_by_index_and_name() {
    let names = vec!["Title Slide".to_string(), "Title and Content".to_string()];
    assert_eq!(
        resolve_layout_index(&LayoutRef::Index(1), &names).unwrap(),
        1
    );
    assert_eq!(
        resolve_layout_index(
            &LayoutRef::Name("Title and Content".to_string()),
            &names
        )
        .unwrap(),
        1
    );
    let err = resolve_layout_index(&LayoutRef::Name("Missing".to_string()), &names).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("layout 'Missing' not found"));
    assert!(msg.contains("Title Slide"));
    assert!(resolve_layout_index(&LayoutRef::Index(6), &names).is_err());
}

#[test]
fn layout_names_come_from_package_in_order() {
    let template = template_pptx();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&template)).unwrap();
    let mut parts = BTreeMap::new();
    for name in archive.file_names().map(|s| s.to_string()).collect::<Vec<_>>() {
        if name.ends_with('/') {
            continue;
        }
        let mut file = archive.by_name(&name).unwrap();
        let mut buf = Vec::new();
        file.read_to_end(&mut buf).unwrap();
        if let Ok(xml) = String::from_utf8(buf) {
            parts.insert(name, xml);
        }
    }
    let names = layout_names_in_package(
        &parts["ppt/presentation.xml"],
        &parts["ppt/_rels/presentation.xml.rels"],
        &parts,
    );
    assert_eq!(names, vec!["Title Slide".to_string(), "Title and Content".to_string()]);
}

#[test]
fn add_slides_appends_with_layout_index_title_bullets_notes() {
    // Upstream test_template_add_slides: slide_count 2 -> 3, texts present.
    let template = template_pptx();
    let spec = parse_add_slides_json(
        r#"{"slides": [{"layout": 1, "title": "Appended", "bullets": ["from layout"], "notes": "appended slide"}]}"#,
    )
    .unwrap();
    let out = append_slides_bytes(&template, &spec).unwrap();
    assert_eq!(slide_count(&template), 2);
    assert_eq!(slide_count(&out), 3);
    let slide3 = read_part(&out, "ppt/slides/slide3.xml");
    assert!(slide3.contains("Appended"));
    assert!(slide3.contains("from layout"));
    assert!(part_joined_text(&slide3).contains("Appended"));
    // Notes part created and linked from the new slide rels.
    let names = part_names(&out);
    assert!(names.iter().any(|n| n.starts_with("ppt/notesSlides/notesSlide")));
    let slide3_rels = read_part(&out, "ppt/slides/_rels/slide3.xml.rels");
    assert!(slide3_rels.contains("slideLayout2.xml"));
    assert!(slide3_rels.contains("notesSlide"));
    // Presentation registry updated.
    let presentation = read_part(&out, "ppt/presentation.xml");
    assert!(presentation.contains("slide3.xml"));
    let presentation_rels = read_part(&out, "ppt/_rels/presentation.xml.rels");
    assert!(presentation_rels.contains("slides/slide3.xml"));
    let content_types = read_part(&out, "[Content_Types].xml");
    assert!(content_types.contains("/ppt/slides/slide3.xml"));
}

#[test]
fn add_blank_layout_title_keeps_explicit_title() {
    // Upstream test_template_add_blank_slide_keeps_explicit_title shape.
    let template = template_pptx();
    let spec = AddSlidesSpec {
        slides: vec![SlideSpec {
            layout: LayoutRef::Index(1),
            title: Some("Blank layout title".to_string()),
            bullets: vec![],
            notes: None,
        }],
    };
    let out = append_slides_bytes(&template, &spec).unwrap();
    let slide3 = read_part(&out, "ppt/slides/slide3.xml");
    assert!(slide3.contains("Blank layout title"));
}

#[test]
fn add_slides_by_name_and_level() {
    let template = template_pptx();
    let spec = parse_add_slides_json(
        r#"{"slides": [{"layout": "Title and Content", "title": "Named", "bullets": [{"text": "Deep", "level": 2}]}]}"#,
    )
    .unwrap();
    let out = append_slides_bytes(&template, &spec).unwrap();
    let slide3 = read_part(&out, "ppt/slides/slide3.xml");
    assert!(slide3.contains("Named"));
    assert!(slide3.contains("lvl=\"2\""));
    assert!(slide3.contains("Deep"));
}

#[test]
fn make_slide_and_notes_xml_are_well_formed() {
    let slide = make_slide_xml(
        Some("T"),
        &[BulletItem {
            text: "b".to_string(),
            level: 1,
        }],
    );
    assert!(slide.contains("T"));
    assert!(slide.contains("lvl=\"1\""));
    let notes = make_notes_xml("line one\nline two");
    assert!(notes.contains("line one"));
    assert!(notes.contains("line two"));
}

#[test]
fn fillable_parts_cover_slides_and_notes_only() {
    assert!(is_fillable_part("ppt/slides/slide1.xml"));
    assert!(is_fillable_part("ppt/notesSlides/notesSlide1.xml"));
    assert!(!is_fillable_part("ppt/slideLayouts/slideLayout1.xml"));
    assert!(!is_fillable_part("ppt/presentation.xml"));
    assert!(!is_fillable_part("ppt/slides/_rels/slide1.xml.rels"));
}

#[test]
fn success_json_shape_matches_script_stdout() {
    let rendered = success_json("out.pptx", 4);
    let parsed: serde_json::Value = serde_json::from_str(&rendered).unwrap();
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["output"], "out.pptx");
    assert_eq!(parsed["tokens_filled"], 4);
}
