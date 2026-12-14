//! Parity oracles for `.pptx` creation, mirroring upstream
//! skills/productivity/microsoft-office/scripts/pptx_create.py @ a6d60ed
//! and its oracles in
//! skills/productivity/microsoft-office/tests/test_powerpoint_skill.py
//! (`test_create_and_outline`: slide count, 16:9 size, texts, tables, image
//! ext, chart categories/values; `test_create_43_size`; `test_create_blank_
//! slide_keeps_explicit_title`; `test_create_polish_features`: background,
//! footer, slide number, hyperlink; template-fill non-ASCII re-read).
//!
//! The oracles drive `pptx_create.py` as a subprocess; here the same spec
//! shapes drive [`create_pptx`]/[`build_pptx`] directly and the same bytes
//! are asserted on the raw OOXML parts (`ppt/presentation.xml`,
//! `ppt/slides/slide*.xml`, `ppt/charts/chart*.xml`,
//! `ppt/notesSlides/notesSlide*.xml`, `ppt/media/*`). Tier: `unit`.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hermes_tools::pptx_create::{
    build_pptx, create_pptx, inches_to_emu, is_chart_type, is_shape_type, layout_index,
    layout_name, parse_spec, pt_to_sz, shape_prst, slide_size_emu, EMU_PER_INCH,
};

/// 1x1 transparent PNG (valid IHDR 1x1, stdlib-generated upstream equivalent).
const TINY_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0,
    0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 8, 153, 99, 248, 15, 4, 0, 9, 251, 3,
    253, 160, 59, 44, 82, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn tmp(name: &str) -> PathBuf {
    static CTR: AtomicU64 = AtomicU64::new(0);
    let n = CTR.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("pptx_create_{n}_{name}"))
}

fn write_tiny_png(path: &Path) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).expect("mkdir");
        }
    }
    std::fs::write(path, TINY_PNG).expect("write png");
}

fn parts_of(pptx: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut zf = zip::ZipArchive::new(std::io::Cursor::new(pptx)).expect("valid zip");
    let mut out = HashMap::new();
    for i in 0..zf.len() {
        let mut entry = zf.by_index(i).expect("zip entry");
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("read entry");
        out.insert(entry.name().to_string(), bytes);
    }
    out
}

fn zip_parts(pptx: &Path) -> HashMap<String, Vec<u8>> {
    let bytes = std::fs::read(pptx).expect("read pptx");
    parts_of(&bytes)
}

fn part_text(parts: &HashMap<String, Vec<u8>>, name: &str) -> String {
    let bytes = parts
        .get(name)
        .unwrap_or_else(|| panic!("missing part {name}"));
    String::from_utf8(bytes.clone()).expect("xml utf-8")
}

/// Upstream `deck` fixture: every create feature in one spec.
fn full_spec(png: &Path) -> serde_json::Value {
    serde_json::json!({
        "slide_size": "16:9",
        "slides": [
            {"layout": "title", "title": "Annual Review",
             "subtitle": "Fiscal year 2026",
             "notes": "Welcome the audience."},
            {"layout": "title_content", "title": "Agenda",
             "bullets": [
                 "Overview",
                 {"text": "Details", "level": 1, "bold": true,
                  "size": 20, "color": "CC0000", "font": "Arial"},
                 {"text": "Deep dive", "level": 2, "italic": true}],
             "notes": "Keep this under two minutes."},
            {"layout": "blank",
             "images": [{"path": png.to_string_lossy(), "left": 0.5, "top": 0.5,
                         "width": 2, "height": 2}],
             "tables": [{"left": 3, "top": 1, "width": 6, "height": 2,
                         "rows": [["Region", "Sales"],
                                  ["North", "120"], ["South", "80"]]}],
             "shapes": [{"type": "rounded_rectangle", "left": 10,
                         "top": 1, "width": 2.5, "height": 1,
                         "fill": "4472C4", "text": "Callout",
                         "text_color": "FFFFFF"}]},
            {"layout": "title_only", "title": "Charts",
             "charts": [
                 {"type": "bar", "left": 0.5, "top": 1.5, "width": 4,
                  "height": 3, "title": "Sales",
                  "categories": ["Q1", "Q2"],
                  "series": {"North": [10, 20], "South": [7, 13]}},
                 {"type": "line", "left": 4.7, "top": 1.5, "width": 4,
                  "height": 3, "categories": ["Jan", "Feb", "Mar"],
                  "series": {"Trend": [1, 3, 2]}},
                 {"type": "pie", "left": 8.9, "top": 1.5, "width": 4,
                  "height": 3, "categories": ["A", "B", "C"],
                  "series": {"Share": [50, 30, 20]}}]}
        ]
    })
}

fn created_deck(dir: &Path) -> (PathBuf, HashMap<String, Vec<u8>>) {
    let png = dir.join("red.png");
    write_tiny_png(&png);
    let spec_path = dir.join("deck.json");
    std::fs::write(&spec_path, full_spec(&png).to_string()).expect("write spec");
    let out = dir.join("deck.pptx");
    let summary = create_pptx(&spec_path, &out).expect("create");
    assert_eq!(summary.slides, 4);
    assert!(out.exists());
    let parts = zip_parts(&out);
    (out, parts)
}

#[test]
fn slide_count_and_size() {
    let dir = tmp("full");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_deck(&dir);
    let pres = part_text(&parts, "ppt/presentation.xml");
    assert_eq!(pres.matches("<p:sldId ").count(), 4);
    let (sw, sh) = slide_size_emu("16:9");
    assert!(pres.contains(&format!("cx=\"{sw}\"")));
    assert!(pres.contains(&format!("cy=\"{sh}\"")));
    assert!((sw as f64 / EMU_PER_INCH - 13.333).abs() < 0.01);
    assert_eq!(sh, inches_to_emu(7.5));
    let (w43, h43) = slide_size_emu("4:3");
    assert_eq!((w43, h43), (inches_to_emu(10.0), inches_to_emu(7.5)));
}

#[test]
fn texts_tables_notes_roundtrip() {
    let dir = tmp("texts");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_deck(&dir);
    let s1 = part_text(&parts, "ppt/slides/slide1.xml");
    assert!(s1.contains("Annual Review"));
    assert!(s1.contains("Fiscal year 2026"));
    let s2 = part_text(&parts, "ppt/slides/slide2.xml");
    assert!(s2.contains("Overview"));
    assert!(s2.contains("Deep dive"));
    assert!(s2.contains("lvl=\"2\""));
    let s3 = part_text(&parts, "ppt/slides/slide3.xml");
    assert!(s3.contains("Region"));
    assert!(s3.contains("South"));
    assert!(s3.contains("80"));
    assert!(s3.contains("Callout"));
    let n1 = part_text(&parts, "ppt/notesSlides/notesSlide1.xml");
    assert!(n1.contains("Welcome the audience."));
    let n2 = part_text(&parts, "ppt/notesSlides/notesSlide2.xml");
    assert!(n2.contains("Keep this under two minutes."));
}

#[test]
fn bullet_styling_survives() {
    let dir = tmp("style");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_deck(&dir);
    let s2 = part_text(&parts, "ppt/slides/slide2.xml");
    assert!(s2.contains("b=\"1\""));
    assert!(s2.contains("i=\"1\""));
    assert!(s2.contains(&format!("sz=\"{}\"", pt_to_sz(20.0))));
    assert!(s2.contains("val=\"CC0000\""));
    assert!(s2.contains("typeface=\"Arial\""));
    assert!(s2.contains("lvl=\"1\""));
}

#[test]
fn image_inventory_and_shape_fill() {
    let dir = tmp("media");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_deck(&dir);
    let media: Vec<&String> = parts
        .keys()
        .filter(|k| k.starts_with("ppt/media/"))
        .collect();
    assert_eq!(media.len(), 1);
    let bytes = &parts[media[0]];
    assert_eq!(&bytes[0..8], &TINY_PNG[0..8]);
    let s3 = part_text(&parts, "ppt/slides/slide3.xml");
    assert!(s3.contains("<p:pic>"));
    assert!(s3.contains("r:embed=\"rId"));
    assert!(s3.contains("prst=\"roundRect\""));
    assert!(s3.contains("val=\"4472C4\""));
    assert!(s3.contains("val=\"FFFFFF\""));
}

#[test]
fn three_charts_with_data() {
    let dir = tmp("charts");
    std::fs::create_dir_all(&dir).unwrap();
    let (_out, parts) = created_deck(&dir);
    let chart_parts: Vec<&String> = parts
        .keys()
        .filter(|k| k.starts_with("ppt/charts/"))
        .collect();
    assert_eq!(chart_parts.len(), 3);
    let bar = part_text(&parts, "ppt/charts/chart1.xml");
    assert!(bar.contains("<c:barChart>"));
    assert!(bar.contains("Q1"));
    assert!(bar.contains("Q2"));
    assert!(bar.contains("North"));
    assert!(bar.contains("<c:v>10"));
    assert!(bar.contains("<c:v>20"));
    assert!(bar.contains("Sales"));
    let line = part_text(&parts, "ppt/charts/chart2.xml");
    assert!(line.contains("<c:lineChart>"));
    assert!(line.contains("Trend"));
    let pie = part_text(&parts, "ppt/charts/chart3.xml");
    assert!(pie.contains("<c:pieChart>"));
    assert!(pie.contains("Share"));
    let s4 = part_text(&parts, "ppt/slides/slide4.xml");
    assert_eq!(s4.matches("<p:graphicFrame>").count(), 3);
    assert!(s4.contains("r:id=\"rId"));
}

#[test]
fn size_43_and_blank_title() {
    let dir = tmp("sizes");
    std::fs::create_dir_all(&dir).unwrap();
    let spec = serde_json::json!({"slide_size": "4:3",
        "slides": [{"layout": "title", "title": "T"}]});
    let parsed = parse_spec(&spec).expect("parse");
    let bytes = build_pptx(&parsed).expect("build");
    let parts = parts_of(&bytes);
    let text = part_text(&parts, "ppt/presentation.xml");
    assert!(text.contains(&format!("cx=\"{}\"", inches_to_emu(10.0))));

    let spec_path = dir.join("small.json");
    std::fs::write(&spec_path, spec.to_string()).expect("write");
    let out = dir.join("small.pptx");
    let summary = create_pptx(&spec_path, &out).expect("create");
    assert_eq!(summary.slides, 1);
    let parts = zip_parts(&out);
    assert!(part_text(&parts, "ppt/slides/slide1.xml").contains(">T<"));

    let blank = serde_json::json!({"slides": [
        {"layout": "blank", "title": "Visible title"}]});
    let parsed = parse_spec(&blank).expect("parse");
    let bytes = build_pptx(&parsed).expect("build");
    let blank_parts = parts_of(&bytes);
    assert!(part_text(&blank_parts, "ppt/slides/slide1.xml").contains("Visible title"));

    let null_title = serde_json::json!({"slides": [
        {"layout": "blank", "title": serde_json::Value::Null}]});
    let parsed = parse_spec(&null_title).expect("parse");
    assert!(parsed.slides[0].title.is_none());
}

#[test]
fn polish_background_footer_number_link() {
    let dir = tmp("polish");
    std::fs::create_dir_all(&dir).unwrap();
    let spec = serde_json::json!({"slides": [
        {"layout": "title_content", "title": "Polished",
         "background": "112233", "footer": "Confidential draft",
         "slide_number": true,
         "bullets": [{"text": "Visit example",
                      "link": "https://example.com/info"}]}]});
    let parsed = parse_spec(&spec).expect("parse");
    assert_eq!(parsed.slides[0].background.as_deref(), Some("112233"));
    let bytes = build_pptx(&parsed).expect("build");
    let parts = parts_of(&bytes);
    let text = part_text(&parts, "ppt/slides/slide1.xml");
    assert!(text.contains("val=\"112233\""));
    assert!(text.contains("Confidential draft"));
    assert!(text.contains("idx=\"11\""));
    assert!(text.contains("idx=\"12\""));
    assert!(text.contains("hlinkClick"));
    let rels = part_text(&parts, "ppt/slides/_rels/slide1.xml.rels");
    assert!(rels.contains("https://example.com/info"));
}

#[test]
fn non_ascii_survives() {
    let dir = tmp("unicode");
    std::fs::create_dir_all(&dir).unwrap();
    let city = "Z\u{00fc}rich \u{2014} \u{2018}Bericht\u{2019}";
    let spec = serde_json::json!({"slides": [
        {"layout": "title", "title": format!("{city} report"),
         "subtitle": "Prepared by Beispiel GmbH",
         "notes": format!("Deck for {city}.")}]});
    let parsed = parse_spec(&spec).expect("parse");
    let bytes = build_pptx(&parsed).expect("build");
    let parts = parts_of(&bytes);
    let slide = part_text(&parts, "ppt/slides/slide1.xml");
    assert!(slide.contains(&format!("{city} report")));
    let notes = part_text(&parts, "ppt/notesSlides/notesSlide1.xml");
    assert!(notes.contains(&format!("Deck for {city}.")));
}

#[test]
fn mappings_and_validation() {
    assert_eq!(layout_index("title"), 0);
    assert_eq!(layout_index("title_content"), 1);
    assert_eq!(layout_index("section"), 2);
    assert_eq!(layout_index("two_content"), 3);
    assert_eq!(layout_index("title_only"), 5);
    assert_eq!(layout_index("blank"), 6);
    assert_eq!(layout_index("nope"), 1);
    assert_eq!(layout_name(0), "Title Slide");
    assert_eq!(layout_name(6), "Blank");
    assert_eq!(shape_prst("rectangle"), "rect");
    assert_eq!(shape_prst("rounded_rectangle"), "roundRect");
    assert_eq!(shape_prst("oval"), "ellipse");
    assert_eq!(shape_prst("diamond"), "diamond");
    assert_eq!(shape_prst("right_arrow"), "rightArrow");
    assert_eq!(shape_prst("chevron"), "chevron");
    assert_eq!(shape_prst("unknown"), "rect");
    assert!(is_shape_type("oval"));
    assert!(!is_shape_type("star"));
    assert!(is_chart_type("bar_h"));
    assert!(!is_chart_type("scatter"));

    let bad_color = serde_json::json!({"slides": [
        {"bullets": [{"text": "x", "color": "ZZZZZZ"}]}]});
    assert!(parse_spec(&bad_color).is_err());
    let bad_fill = serde_json::json!({"slides": [
        {"shapes": [{"fill": "nope"}]}]});
    assert!(parse_spec(&bad_fill).is_err());
    let no_rows = serde_json::json!({"slides": [
        {"tables": [{"left": 1}]}]});
    assert!(parse_spec(&no_rows).is_err());
    let no_cats = serde_json::json!({"slides": [
        {"charts": [{"series": {"A": [1]}}]}]});
    assert!(parse_spec(&no_cats).is_err());
    let no_series = serde_json::json!({"slides": [
        {"charts": [{"categories": ["A"]}]}]});
    assert!(parse_spec(&no_series).is_err());
    let no_path = serde_json::json!({"slides": [
        {"images": [{"left": 1}]}]});
    assert!(parse_spec(&no_path).is_err());

    let missing = tmp("missing_spec.json");
    assert!(create_pptx(&missing, &tmp("never.pptx")).is_err());
    let bad = tmp("bad.json");
    std::fs::create_dir_all(bad.parent().unwrap()).unwrap();
    std::fs::write(&bad, "{nope").expect("write");
    assert!(create_pptx(&bad, &tmp("never2.pptx")).is_err());
}
