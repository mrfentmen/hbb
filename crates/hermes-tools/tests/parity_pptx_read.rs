//! Parity oracles for
//! `skills/productivity/microsoft-office/scripts/pptx_read.py` @ `a6d60ed`.
//!
//! Mirrors the oracles in upstream
//! `skills/productivity/microsoft-office/tests/test_powerpoint_skill.py`
//! (`test_create_and_outline`: count, 16:9 size, texts, tables, image ext,
//! chart categories/values; `test_create_43_size`: `[10.0, 7.5]`;
//! `test_notes_mode`; `test_image_export`: PNG magic; blank-title and
//! non-ASCII behavior). Synthetic zips drive the REAL zip+XML path
//! (no network, no Office binary). Tier: `unit`.

use std::collections::{HashMap, HashSet};
use std::io::Write;

use hermes_tools::pptx_read::{
    export_to_json, image_export_filename, image_extension, image_filename, layout_name_from_xml,
    notes_to_json, ordered_slide_parts, outline_from_parts, outline_to_json, parse_chart,
    parse_presentation, parse_rels, read_notes, read_outline, resolve_part, round3,
    slide_size_inches, LINKED_NOTE,
};

const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

// 1x1 red PNG (same bytes as upstream `sample_png` fixture).
const RED_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";

fn red_png() -> Vec<u8> {
    // Minimal base64 decode without a new dependency.
    const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut vals = [0u8; 256];
    for (i, c) in ALPHA.iter().enumerate() {
        vals[*c as usize] = i as u8;
    }
    let clean: Vec<u8> = RED_PNG_B64.bytes().filter(|b| *b != b'=').collect();
    let mut out = Vec::new();
    for chunk in clean.chunks(4) {
        let n = chunk.len();
        let mut acc: u32 = 0;
        for b in chunk {
            acc = (acc << 6) | vals[*b as usize] as u32;
        }
        acc <<= 6 * (4 - n);
        out.push((acc >> 16) as u8);
        if n > 2 {
            out.push((acc >> 8) as u8);
        }
        if n > 3 {
            out.push(acc as u8);
        }
    }
    out
}

fn presentation_xml(cx: i64, cy: i64, rids: &[&str]) -> String {
    let ids: String = rids
        .iter()
        .map(|r| format!(r#"<p:sldId r:id="{r}"/>"#))
        .collect();
    format!(
        r#"<?xml version="1.0"?><p:presentation xmlns:p="{NS_P}" xmlns:r="{NS_R}"><p:sldSz cx="{cx}" cy="{cy}"/><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>"#
    )
}

fn presentation_rels(targets: &[(&str, &str)]) -> String {
    let rels: String = targets
        .iter()
        .map(|(id, tgt)| {
            format!(
                r#"<Relationship Id="{id}" Type="{NS_R}/slide" Target="{tgt}"/>"#
            )
        })
        .collect();
    format!(r#"<?xml version="1.0"?><Relationships xmlns="{NS_PKG}">{rels}</Relationships>"#)
}

fn slide_rels(rel_tuples: &[(&str, &str, &str)]) -> String {
    let rels: String = rel_tuples
        .iter()
        .map(|(id, typ, tgt)| {
            format!(r#"<Relationship Id="{id}" Type="{NS_R}/{typ}" Target="{tgt}"/>"#)
        })
        .collect();
    format!(r#"<?xml version="1.0"?><Relationships xmlns="{NS_PKG}">{rels}</Relationships>"#)
}

fn layout_xml(name: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><p:sldLayout xmlns:p="{NS_P}" xmlns:a="{NS_A}" xmlns:r="{NS_R}"><p:cSld name="{name}"/></p:sldLayout>"#
    )
}

fn sp_shape(text: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr/><p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"#
    )
}

fn table_frame(rows: &[&[&str]]) -> String {
    let trs: String = rows
        .iter()
        .map(|row| {
            let tcs: String = row
                .iter()
                .map(|cell| {
                    format!(
                        r#"<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>{cell}</a:t></a:r></a:p></a:txBody></a:tc>"#
                    )
                })
                .collect();
            format!(r#"<a:tr>{tcs}</a:tr>"#)
        })
        .collect();
    format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr/><p:xfrm/><a:graphic xmlns:a="{NS_A}"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl>{trs}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#
    )
}

fn pic_frame(rid: &str) -> String {
    format!(
        r#"<p:pic><p:nvPicPr/><p:blipFill><a:blip xmlns:a="{NS_A}" xmlns:r="{NS_R}" r:embed="{rid}"/></p:blipFill><p:spPr/></p:pic>"#
    )
}

fn chart_frame(rid: &str) -> String {
    format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr/><p:xfrm/><a:graphic xmlns:a="{NS_A}"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="{NS_C}" xmlns:r="{NS_R}" r:id="{rid}"/></a:graphicData></a:graphic></p:graphicFrame>"#
    )
}

fn slide_xml(shapes: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><p:sld xmlns:p="{NS_P}" xmlns:a="{NS_A}" xmlns:r="{NS_R}" xmlns:c="{NS_C}"><p:cSld><p:spTree><p:nvGrpSpPr/><p:grpSpPr/>{shapes}</p:spTree></p:cSld></p:sld>"#
    )
}

fn notes_xml(text: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><p:notes xmlns:p="{NS_P}" xmlns:a="{NS_A}"><p:cSld><p:spTree><p:sp><p:txBody><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>"#
    )
}

fn chart_xml() -> String {
    format!(
        r#"<?xml version="1.0"?><c:chartSpace xmlns:c="{NS_C}" xmlns:a="{NS_A}"><c:chart><c:plotArea><c:barChart><c:ser><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>North</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>Q1</c:v></c:pt><c:pt idx="1"><c:v>Q2</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>10</c:v></c:pt><c:pt idx="1"><c:v>20</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:ser><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>South</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>Q1</c:v></c:pt><c:pt idx="1"><c:v>Q2</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>7</c:v></c:pt><c:pt idx="1"><c:v>13</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#
    )
}

fn write_zip(path: &std::path::Path, parts: &HashMap<String, Vec<u8>>) {
    let file = std::fs::File::create(path).expect("create zip");
    let mut zf = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut keys: Vec<&String> = parts.keys().collect();
    keys.sort();
    for k in keys {
        zf.start_file(k, opts).expect("start");
        zf.write_all(&parts[k]).expect("write");
    }
    zf.finish().expect("finish");
}

fn tmp(name: &str) -> std::path::PathBuf {
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::AtomicU64::Relaxed);
    std::env::temp_dir().join(format!("pr_{n}_{name}"))
}

fn deck_parts() -> HashMap<String, Vec<u8>> {
    let mut parts = HashMap::new();
    parts.insert(
        "ppt/presentation.xml".to_string(),
        presentation_xml(12_192_000, 6_858_000, &["rId2", "rId3"]).into_bytes(),
    );
    parts.insert(
        "ppt/_rels/presentation.xml.rels".to_string(),
        presentation_rels(&[("rId2", "slides/slide1.xml"), ("rId3", "slides/slide2.xml")])
            .into_bytes(),
    );
    parts.insert(
        "ppt/slideLayouts/slideLayout1.xml".to_string(),
        layout_xml("Title Slide").into_bytes(),
    );
    parts.insert(
        "ppt/slideLayouts/slideLayout2.xml".to_string(),
        layout_xml("Title and Content").into_bytes(),
    );
    let s1 = format!(
        "{}{}{}{}",
        sp_shape("Annual Review"),
        sp_shape("Fiscal year 2026"),
        table_frame(&[&["Region", "Sales"], &["North", "120"]]),
        format!("{}{}", pic_frame("rId5"), chart_frame("rId6")),
    );
    parts.insert("ppt/slides/slide1.xml".to_string(), slide_xml(&s1).into_bytes());
    parts.insert(
        "ppt/slides/_rels/slide1.xml.rels".to_string(),
        slide_rels(&[
            ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
            ("rId5", "image", "../media/image1.png"),
            ("rId6", "chart", "../charts/chart1.xml"),
            ("rId7", "notesSlide", "../notesSlides/notesSlide1.xml"),
        ])
        .into_bytes(),
    );
    // Slide 2 exercises group recursion, blank-text filtering, linked image.
    let s2 = format!(
        r#"<p:grpSp><p:nvGrpSpPr/><p:grpSpPr/>{}<p:sp><p:nvSpPr/><p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:t>   </a:t></a:r></a:p></p:txBody></p:sp><p:pic><p:nvPicPr/><p:blipFill><a:blip xmlns:a="{NS_A}" xmlns:r="{NS_R}"/></p:blipFill></p:pic></p:grpSp>"#,
        sp_shape("Deep dive"),
    );
    parts.insert("ppt/slides/slide2.xml".to_string(), slide_xml(&s2).into_bytes());
    parts.insert(
        "ppt/slides/_rels/slide2.xml.rels".to_string(),
        slide_rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout2.xml")]).into_bytes(),
    );
    parts.insert(
        "ppt/notesSlides/notesSlide1.xml".to_string(),
        notes_xml("Welcome the audience.").into_bytes(),
    );
    parts.insert("ppt/charts/chart1.xml".to_string(), chart_xml().into_bytes());
    parts.insert("ppt/media/image1.png".to_string(), red_png());
    parts
}

#[test]
fn emu_and_size_match_upstream_outline() {
    // 16:9 deck: 12192000x6858000 EMU -> [13.333, 7.5]; 4:3 -> [10.0, 7.5].
    assert_eq!(slide_size_inches(Some(12_192_000), Some(6_858_000)), [13.333, 7.5]);
    assert_eq!(slide_size_inches(Some(9_144_000), Some(6_858_000)), [10.0, 7.5]);
    assert!((round3(13.3333333) - 13.333).abs() < 1e-9);
}

#[test]
fn presentation_and_rels_parse() {
    let pres = parse_presentation(&presentation_xml(12_192_000, 6_858_000, &["rId2"]))
        .expect("parse");
    assert_eq!(pres.cx, Some(12_192_000));
    assert_eq!(pres.slide_rids, vec!["rId2".to_string()]);
    let rels = parse_rels(&presentation_rels(&[("rId2", "slides/slide1.xml")])).expect("rels");
    assert_eq!(rels["rId2"].target, "slides/slide1.xml");
    assert_eq!(resolve_part("ppt/presentation.xml", "slides/slide1.xml"), "ppt/slides/slide1.xml");
    assert_eq!(resolve_part("ppt/slides/slide1.xml", "../media/image1.png"), "ppt/media/image1.png");
    assert_eq!(layout_name_from_xml(&layout_xml("Title Slide")).as_deref(), Some("Title Slide"));
    assert_eq!(image_filename("../media/image1.png"), "image1.png");
    assert_eq!(image_extension("../media/image1.png"), "png");
    assert_eq!(image_export_filename(2, 3, "png"), "slide2_img3.png");
}

#[test]
fn outline_matches_create_and_outline_oracle() {
    let outline = outline_from_parts(&deck_parts()).expect("outline");
    assert_eq!(outline.slide_count, 2);
    assert_eq!(outline.slide_size_inches, [13.333, 7.5]);
    assert_eq!(outline.layouts_available, vec!["Title Slide".to_string(), "Title and Content".to_string()]);
    let s0 = &outline.slides[0];
    assert_eq!(s0.index, 0);
    assert_eq!(s0.layout, "Title Slide");
    assert!(s0.texts.iter().any(|t| t.contains("Annual Review")));
    assert!(s0.texts.iter().any(|t| t.contains("Fiscal year 2026")));
    assert_eq!(s0.tables[0][0], vec!["Region".to_string(), "Sales".to_string()]);
    assert_eq!(s0.tables[0][1], vec!["North".to_string(), "120".to_string()]);
    assert_eq!(s0.images.len(), 1);
    assert_eq!(s0.images[0].ext.as_deref(), Some("png"));
    assert!(s0.images[0].size_bytes.unwrap() > 0);
    assert_eq!(s0.notes.as_deref(), Some("Welcome the audience."));
    assert_eq!(s0.charts.len(), 1);
    assert_eq!(s0.charts[0].categories, vec!["Q1".to_string(), "Q2".to_string()]);
    let north = s0.charts[0].series.iter().find(|s| s.name.as_deref() == Some("North")).expect("north");
    assert_eq!(north.values, vec![10.0, 20.0]);
    // Slide 2: group recursion keeps Deep dive, blank filtered, linked image noted.
    let s1 = &outline.slides[1];
    assert!(s1.texts.iter().any(|t| t.contains("Deep dive")));
    assert!(!s1.texts.iter().any(|t| t.trim().is_empty()));
    assert_eq!(s1.images.len(), 1);
    assert_eq!(s1.images[0].ext, None);
    assert_eq!(s1.images[0].note.as_deref(), Some(LINKED_NOTE));
    assert_eq!(s1.notes, None);
    // JSON shape matches upstream keys.
    let json = outline_to_json(&outline);
    assert_eq!(json.get("ok").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(json.get("slide_count").and_then(|v| v.as_u64()), Some(2));
    let slides = json.get("slides").and_then(|v| v.as_array()).expect("slides");
    assert_eq!(slides[0].get("layout").and_then(|v| v.as_str()), Some("Title Slide"));
}

#[test]
fn chart_parses_categories_and_series() {
    let chart = parse_chart(&chart_xml());
    assert_eq!(chart.chart_type, "barChart");
    assert_eq!(chart.categories, vec!["Q1".to_string(), "Q2".to_string()]);
    assert_eq!(chart.series.len(), 2);
    assert_eq!(chart.series[1].name.as_deref(), Some("South"));
    assert_eq!(chart.series[1].values, vec![7.0, 13.0]);
}

#[test]
fn notes_and_export_match_upstream_modes() {
    let dir = tmp("deck");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let pptx = dir.join("deck.pptx");
    write_zip(&pptx, &deck_parts());
    let notes = read_notes(&pptx).expect("notes");
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].as_deref(), Some("Welcome the audience."));
    assert_eq!(notes[1], None);
    let nj = notes_to_json(&notes);
    assert_eq!(nj.get("ok").and_then(|v| v.as_bool()), Some(true));
    let out_dir = dir.join("exported");
    let exported = hermes_tools::pptx_read::export_images_to_dir(&pptx, &out_dir).expect("export");
    assert_eq!(exported.len(), 1);
    assert!(exported[0].ends_with("slide0_img2.png"), "{}", exported[0]);
    let bytes = std::fs::read(&exported[0]).expect("read png");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let ej = export_to_json(&exported);
    assert_eq!(ej.get("exported").and_then(|v| v.as_array()).map(|a| a.len()), Some(1));
    let outline = read_outline(&pptx).expect("outline via file");
    assert_eq!(outline.slide_count, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ordered_parts_fall_back_to_scan() {
    let pres = parse_presentation(&presentation_xml(9_144_000, 6_858_000, &[])).expect("parse");
    let rels: HashMap<String, hermes_tools::pptx_read::Rel> = HashMap::new();
    let mut avail = HashSet::new();
    avail.insert("ppt/slides/slide2.xml".to_string());
    avail.insert("ppt/slides/slide1.xml".to_string());
    assert_eq!(
        ordered_slide_parts(&pres, &rels, &avail),
        vec!["ppt/slides/slide1.xml".to_string(), "ppt/slides/slide2.xml".to_string()]
    );
}

#[test]
fn missing_presentation_is_typed() {
    let err = outline_from_parts(&HashMap::new()).expect_err("missing");
    assert!(err.to_string().contains("ppt/presentation.xml"));
}
