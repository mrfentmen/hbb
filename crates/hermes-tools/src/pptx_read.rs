//! Read a `.pptx`: JSON outline, notes, or export embedded pictures.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/pptx_read.py`
//! @ `a6d60ed` (131 LOC). Modes: `--outline` (default) JSON with per-slide
//! layout, texts, tables, notes, chart data and image inventory; `--notes`
//! JSON list of speaker notes per slide; `--images DIR` export embedded
//! pictures to files.
//!
//! Upstream behavior is pinned by
//! `skills/productivity/microsoft-office/tests/test_powerpoint_skill.py`
//! (`test_create_and_outline`: slide count, 16:9 size ~13.333 in, texts,
//! tables, image ext, chart categories/values; `test_create_43_size`:
//! 4:3 size `[10.0, 7.5]`; `test_notes_mode`; `test_image_export`: one PNG
//! with PNG magic; template/edit/chart-op tests re-read the outline).
//!
//! PORT SEAMS (same house pattern as `pptx_render` + `read_extract` OOXML):
//! no Office library and no new dependency (`zip` + `roxmltree` +
//! `serde_json` already in `Cargo.toml`). The CLI surface (`pptx`,
//! `--outline`/`--notes`/`--images DIR`, JSON to stdout, exit 0) is a caller
//! concern; this module owns the defaults, the outline record shape, the
//! export filename rule, and the typed errors. Real `.pptx` bytes are read
//! through [`read_outline`] / [`export_images_to_dir`]; pure parsing lives
//! in [`outline_from_parts`] / [`parse_chart`] so tests drive synthetic
//! zips with no network.
//!
//! DOCUMENTED DIVERGENCES from the Python script:
//! - `slide_count` is the `p:sldIdLst` length when `ppt/presentation.xml`
//!   parses, else the sorted `ppt/slides/slide*.xml` count (same number for
//!   well-formed decks).
//! - `layout` resolves via the slide rel `slideLayout` target's `p:cSld`
//!   `name`; unresolvable layouts report `""` (upstream always resolves).
//! - `chart.type` reports the OOXML plot local name (`barChart`,
//!   `lineChart`, `pieChart`, ...) while upstream reports
//!   `str(chart.chart_type)` (the `python-pptx` enum label). Categories and
//!   series values are the pinned contract; the type label is not asserted
//!   upstream.
//! - `round(..., 3)` uses half-away-from-zero; Python `round` is
//!   half-even. Identical except on exact `.0005` ties.
//! - JSON `ensure_ascii=True` escaping is a CLI rendering choice; the
//!   structured [`outline_to_json`] keeps UTF-8 (equal after `json.loads`).

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use serde_json::{json, Value};

/// EMU per inch (Office Open XML unit).
pub const EMU_PER_INCH: f64 = 914_400.0;
/// `note` marker for linked or unreadable pictures, byte-identical upstream.
pub const LINKED_NOTE: &str = "linked or unreadable";

const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Typed failure reading a `.pptx` package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PptxError {
    Io(String),
    Zip(String),
    Xml(String),
    MissingPart(String),
}

impl std::fmt::Display for PptxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(msg) | Self::Zip(msg) | Self::Xml(msg) | Self::MissingPart(msg) => {
                write!(f, "{msg}")
            }
        }
    }
}

impl std::error::Error for PptxError {}

/// One embedded (or linked) picture in the outline inventory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    pub filename: Option<String>,
    pub ext: Option<String>,
    pub size_bytes: Option<u64>,
    pub note: Option<String>,
}

/// One chart series: optional name plus numeric values.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesInfo {
    pub name: Option<String>,
    pub values: Vec<f64>,
}

/// Chart data for one `graphicFrame`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartInfo {
    /// OOXML plot local name (`barChart`, `lineChart`, ...).
    pub chart_type: String,
    pub categories: Vec<String>,
    pub series: Vec<SeriesInfo>,
}

/// One slide record in the outline.
#[derive(Debug, Clone, PartialEq)]
pub struct SlideRecord {
    pub index: usize,
    pub layout: String,
    pub texts: Vec<String>,
    pub tables: Vec<Vec<Vec<String>>>,
    pub images: Vec<ImageInfo>,
    pub charts: Vec<ChartInfo>,
    pub notes: Option<String>,
}

/// Full `--outline` payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub slide_size_inches: [f64; 2],
    pub slide_count: usize,
    pub layouts_available: Vec<String>,
    pub slides: Vec<SlideRecord>,
}

/// `ppt/presentation.xml`: slide size plus ordered slide `r:id`s.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresentationInfo {
    pub cx: Option<i64>,
    pub cy: Option<i64>,
    pub slide_rids: Vec<String>,
}

/// One package relationship: `Id -> (Type, Target)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rel {
    pub rel_type: String,
    pub target: String,
}

/// EMU to inches (`Emu(...).inches` upstream).
pub fn emu_to_inches(emu: i64) -> f64 {
    emu as f64 / EMU_PER_INCH
}

/// `round(v, 3)` upstream (half-away here; ties differ, see docs).
pub fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Slide size in inches from `cx`/`cy`; missing falls back to the
/// `python-pptx` default template (`10.0 x 7.5`).
pub fn slide_size_inches(cx: Option<i64>, cy: Option<i64>) -> [f64; 2] {
    let w = cx.map(emu_to_inches).unwrap_or(10.0);
    let h = cy.map(emu_to_inches).unwrap_or(7.5);
    [round3(w), round3(h)]
}

/// Export filename rule: `slide{i}_img{j}.{ext}` (upstream `export_images`).
pub fn image_export_filename(slide_idx: usize, shape_idx: usize, ext: &str) -> String {
    format!("slide{slide_idx}_img{shape_idx}.{ext}")
}

/// Basename of a zip part target (`image1.png` from `../media/image1.png`).
pub fn image_filename(target: &str) -> String {
    target.rsplit('/').next().unwrap_or(target).to_string()
}

/// Extension without dot, lowercased (`png`); `bin` when absent.
pub fn image_extension(target: &str) -> String {
    let base = target.rsplit('/').next().unwrap_or(target);
    match base.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => ext.to_ascii_lowercase(),
        _ => "bin".to_string(),
    }
}

/// POSIX normalize for zip part names (same as `read_extract`).
fn posix_normpath(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    parts.join("/")
}

/// Resolve a rel `Target` against a part name (`ppt/slides/slide1.xml` +
/// `../media/image1.png` -> `ppt/media/image1.png`).
pub fn resolve_part(base_part: &str, target: &str) -> String {
    if target.starts_with('/') {
        return posix_normpath(target.trim_start_matches('/'));
    }
    let dir = base_part.rfind('/').map(|i| &base_part[..i]).unwrap_or("");
    if dir.is_empty() {
        return posix_normpath(target);
    }
    posix_normpath(&format!("{dir}/{target}"))
}

/// Parse `ppt/presentation.xml` into size plus ordered slide `r:id`s.
pub fn parse_presentation(xml: &str) -> Result<PresentationInfo, PptxError> {
    let doc =
        roxmltree::Document::parse(xml).map_err(|e| PptxError::Xml(format!("presentation: {e}")))?;
    let mut out = PresentationInfo::default();
    for node in doc.descendants().filter(|n| n.is_element()) {
        let name = node.tag_name();
        if name.namespace() == Some(NS_P) && name.name() == "sldSz" {
            out.cx = node.attribute("cx").and_then(|v| v.parse::<i64>().ok());
            out.cy = node.attribute("cy").and_then(|v| v.parse::<i64>().ok());
        }
        if name.namespace() == Some(NS_P) && name.name() == "sldId" {
            if let Some(rid) = node.attribute((NS_R, "id")) {
                out.slide_rids.push(rid.to_string());
            }
        }
    }
    Ok(out)
}

/// Parse a `.rels` file into `Id -> Rel`.
pub fn parse_rels(xml: &str) -> Result<HashMap<String, Rel>, PptxError> {
    let doc =
        roxmltree::Document::parse(xml).map_err(|e| PptxError::Xml(format!("rels: {e}")))?;
    let mut out = HashMap::new();
    for node in doc.descendants().filter(|n| n.is_element()) {
        if node.tag_name().name() != "Relationship" {
            continue;
        }
        if let Some(id) = node.attribute("Id") {
            out.insert(
                id.to_string(),
                Rel {
                    rel_type: node.attribute("Type").unwrap_or("").to_string(),
                    target: node.attribute("Target").unwrap_or("").to_string(),
                },
            );
        }
    }
    Ok(out)
}

/// Layout display name: `p:cSld` `name` attribute.
pub fn layout_name_from_xml(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    doc.descendants().find_map(|n| {
        if n.is_element()
            && n.tag_name().namespace() == Some(NS_P)
            && n.tag_name().name() == "cSld"
        {
            n.attribute("name").map(str::to_string)
        } else {
            None
        }
    })
}

fn is_elem(n: roxmltree::Node<'_, '_>, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(ns) && n.tag_name().name() == name
}

/// Concatenated `a:t` text of one `a:p` paragraph.
fn paragraph_text(para: roxmltree::Node<'_, '_>) -> String {
    para.descendants()
        .filter(|n| is_elem(*n, NS_A, "t"))
        .filter_map(|n| n.text())
        .collect()
}

/// `p:txBody` / `a:txBody` text: paragraphs joined with `\n`
/// (`TextFrame.text` upstream).
fn txbody_text(txbody: roxmltree::Node<'_, '_>) -> String {
    txbody
        .children()
        .filter(|n| is_elem(*n, NS_A, "p"))
        .map(paragraph_text)
        .collect::<Vec<_>>()
        .join("\n")
}

/// First `p:txBody` child of a shape, if any.
fn shape_txbody(shape: roxmltree::Node<'_, '_>) -> Option<roxmltree::Node<'_, '_>> {
    shape
        .children()
        .find(|n| is_elem(*n, NS_P, "txBody"))
}

/// Shape text when present and non-blank (`has_text_frame` + `strip()`).
fn shape_text(shape: roxmltree::Node<'_, '_>) -> Option<String> {
    let body = shape_txbody(shape)?;
    let text = txbody_text(body);
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Table record for a `graphicFrame` holding `a:tbl`, if any.
fn table_from_frame(frame: roxmltree::Node<'_, '_>) -> Option<Vec<Vec<String>>> {
    let tbl = frame
        .descendants()
        .find(|n| is_elem(*n, NS_A, "tbl"))?;
    let mut rows = Vec::new();
    for tr in tbl.children().filter(|n| is_elem(*n, NS_A, "tr")) {
        let mut row = Vec::new();
        for tc in tr.children().filter(|n| is_elem(*n, NS_A, "tc")) {
            let cell = tc
                .descendants()
                .find(|n| is_elem(*n, NS_A, "txBody"))
                .map(txbody_text)
                .unwrap_or_default();
            row.push(cell);
        }
        rows.push(row);
    }
    Some(rows)
}

/// `(r:embed, r:link)` of a `p:pic`'s `a:blip`, if any.
fn pic_blip(pic: roxmltree::Node<'_, '_>) -> (Option<String>, Option<String>) {
    let Some(blip) = pic.descendants().find(|n| is_elem(*n, NS_A, "blip")) else {
        return (None, None);
    };
    (
        blip.attribute((NS_R, "embed")).map(str::to_string),
        blip.attribute((NS_R, "link")).map(str::to_string),
    )
}

/// `c:chart` `r:id` of a `graphicFrame`, if any.
fn chart_rid(frame: roxmltree::Node<'_, '_>) -> Option<String> {
    frame
        .descendants()
        .find(|n| is_elem(*n, NS_C, "chart"))
        .and_then(|n| n.attribute((NS_R, "id")))
        .map(str::to_string)
}

/// Flatten `p:spTree` / nested `p:grpSp` into shapes in document order
/// (`iter_shapes` upstream, groups descended).
fn collect_flat_shapes(node: roxmltree::Node<'_, '_>, out: &mut Vec<roxmltree::Node<'_, '_>>) {
    for child in node.children().filter(|n| n.is_element()) {
        let tag = child.tag_name();
        if tag.namespace() != Some(NS_P) {
            continue;
        }
        match tag.name() {
            "grpSp" => collect_flat_shapes(child, out),
            "sp" | "cxnSp" | "pic" | "graphicFrame" => out.push(child),
            "spTree" => collect_flat_shapes(child, out),
            _ => {}
        }
    }
}

/// Cache string values: `strCache` wins, else `numCache` stringified
/// (upstream `str(c)` over categories).
fn cache_strings(scope: roxmltree::Node<'_, '_>) -> Vec<String> {
    let cache = scope
        .descendants()
        .find(|n| is_elem(*n, NS_C, "strCache"))
        .or_else(|| scope.descendants().find(|n| is_elem(*n, NS_C, "numCache")));
    let Some(cache) = cache else {
        return Vec::new();
    };
    cache
        .descendants()
        .filter(|n| is_elem(*n, NS_C, "pt"))
        .filter_map(|pt| {
            pt.children()
                .find(|n| is_elem(*n, NS_C, "v"))
                .and_then(|v| v.text())
                .map(|t| t.to_string())
        })
        .collect()
}

/// Series name: first `c:v` under `c:tx`, else first `a:t` (rich text).
fn series_name(ser: roxmltree::Node<'_, '_>) -> Option<String> {
    let tx = ser
        .children()
        .find(|n| is_elem(*n, NS_C, "tx"))?;
    if let Some(v) = tx
        .descendants()
        .filter(|n| is_elem(*n, NS_C, "v"))
        .filter_map(|n| n.text())
        .next()
    {
        let name = v.to_string();
        return if name.trim().is_empty() {
            None
        } else {
            Some(name)
        };
    }
    let rich: String = tx
        .descendants()
        .filter(|n| is_elem(*n, NS_A, "t"))
        .filter_map(|n| n.text())
        .collect();
    if rich.trim().is_empty() {
        None
    } else {
        Some(rich)
    }
}

/// Series values: `c:val` (else `c:yVal`) `pt/v` parsed as `f64`.
fn series_values(ser: roxmltree::Node<'_, '_>) -> Vec<f64> {
    let val = ser
        .children()
        .find(|n| is_elem(*n, NS_C, "val"))
        .or_else(|| ser.children().find(|n| is_elem(*n, NS_C, "yVal")));
    let Some(val) = val else {
        return Vec::new();
    };
    val.descendants()
        .filter(|n| is_elem(*n, NS_C, "pt"))
        .filter_map(|pt| {
            pt.children()
                .find(|n| is_elem(*n, NS_C, "v"))
                .and_then(|v| v.text())
                .and_then(|t| t.trim().parse::<f64>().ok())
        })
        .collect()
}

/// Parse one `c:chartSpace` document (`chart_info` upstream).
pub fn parse_chart(xml: &str) -> ChartInfo {
    let doc = match roxmltree::Document::parse(xml) {
        Ok(doc) => doc,
        Err(_) => {
            return ChartInfo {
                chart_type: "unknown".to_string(),
                categories: Vec::new(),
                series: Vec::new(),
            };
        }
    };
    let Some(area) = doc
        .descendants()
        .find(|n| is_elem(*n, NS_C, "plotArea"))
    else {
        return ChartInfo {
            chart_type: "unknown".to_string(),
            categories: Vec::new(),
            series: Vec::new(),
        };
    };
    let plot = area.children().find(|n| {
        n.is_element()
            && n.tag_name().namespace() == Some(NS_C)
            && n.tag_name().name().ends_with("Chart")
    });
    let chart_type = plot
        .map(|n| n.tag_name().name().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let sers: Vec<roxmltree::Node<'_, '_>> = area
        .descendants()
        .filter(|n| is_elem(*n, NS_C, "ser"))
        .collect();
    let categories = sers
        .first()
        .map(|ser| {
            ser.children()
                .find(|n| is_elem(*n, NS_C, "cat"))
                .or_else(|| ser.children().find(|n| is_elem(*n, NS_C, "xVal")))
                .map(cache_strings)
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let series = sers
        .iter()
        .map(|ser| SeriesInfo {
            name: series_name(*ser),
            values: series_values(*ser),
        })
        .collect();
    ChartInfo {
        chart_type,
        categories,
        series,
    }
}

/// Pure outline from in-memory zip parts (keys like `ppt/slides/slide1.xml`).
pub fn outline_from_parts(parts: &HashMap<String, Vec<u8>>) -> Result<Outline, PptxError> {
    let pres_bytes = parts.get("ppt/presentation.xml").ok_or_else(|| {
        PptxError::MissingPart("ppt/presentation.xml".to_string())
    })?;
    let pres_xml = String::from_utf8_lossy(pres_bytes).into_owned();
    let pres = parse_presentation(&pres_xml)?;
    let pres_rels = match parts.get("ppt/_rels/presentation.xml.rels") {
        Some(bytes) => parse_rels(&String::from_utf8_lossy(bytes))?,
        None => HashMap::new(),
    };
    let mut slide_parts: Vec<String> = pres
        .slide_rids
        .iter()
        .filter_map(|rid| pres_rels.get(rid))
        .map(|rel| resolve_part("ppt/presentation.xml", &rel.target))
        .filter(|p| parts.contains_key(p))
        .collect();
    if slide_parts.is_empty() {
        let mut names: Vec<String> = parts
            .keys()
            .filter(|k| {
                k.starts_with("ppt/slides/slide") && k.ends_with(".xml") && !k.contains("/_rels/")
            })
            .cloned()
            .collect();
        names.sort();
        slide_parts = names;
    }
    let size = slide_size_inches(pres.cx, pres.cy);

    let mut layout_keys: Vec<String> = parts
        .keys()
        .filter(|k| {
            k.starts_with("ppt/slideLayouts/") && k.ends_with(".xml") && !k.contains("/_rels/")
        })
        .cloned()
        .collect();
    layout_keys.sort();
    let mut layouts_available = Vec::new();
    let mut layout_names: HashMap<String, String> = HashMap::new();
    for key in &layout_keys {
        let xml = String::from_utf8_lossy(&parts[key]).into_owned();
        let name = layout_name_from_xml(&xml).unwrap_or_else(|| {
            key.rsplit('/')
                .next()
                .and_then(|b| b.strip_suffix(".xml"))
                .unwrap_or(key)
                .to_string()
        });
        layout_names.insert(key.clone(), name.clone());
        layouts_available.push(name);
    }

    let mut slides = Vec::new();
    for (index, part) in slide_parts.iter().enumerate() {
        let xml = String::from_utf8_lossy(&parts[part]).into_owned();
        let rels_part = format!(
            "ppt/slides/_rels/{}.rels",
            part.rsplit('/').next().unwrap_or(part)
        );
        let rels = match parts.get(&rels_part) {
            Some(bytes) => parse_rels(&String::from_utf8_lossy(bytes))?,
            None => HashMap::new(),
        };
        let layout = rels
            .values()
            .find(|r| r.rel_type.ends_with("/slideLayout"))
            .map(|r| resolve_part(part, &r.target))
            .and_then(|p| layout_names.get(&p).cloned())
            .unwrap_or_default();

        let doc = roxmltree::Document::parse(&xml)
            .map_err(|e| PptxError::Xml(format!("{part}: {e}")))?;
        let sptree = doc
            .descendants()
            .find(|n| is_elem(*n, NS_P, "spTree"));
        let mut flat: Vec<roxmltree::Node<'_, '_>> = Vec::new();
        if let Some(tree) = sptree {
            collect_flat_shapes(tree, &mut flat);
        }

        let mut texts = Vec::new();
        let mut tables = Vec::new();
        let mut images = Vec::new();
        let mut charts = Vec::new();
        for shape in &flat {
            let tag = shape.tag_name();
            match tag.name() {
                "sp" | "cxnSp" => {
                    if let Some(text) = shape_text(*shape) {
                        texts.push(text);
                    }
                }
                "pic" => {
                    let (embed, _) = pic_blip(*shape);
                    let target = embed
                        .as_deref()
                        .and_then(|id| rels.get(id))
                        .map(|r| resolve_part(part, &r.target));
                    match target.as_deref().and_then(|p| parts.get(p)) {
                        Some(blob) => {
                            let t = target.expect("resolved target");
                            images.push(ImageInfo {
                                filename: Some(image_filename(&t)),
                                ext: Some(image_extension(&t)),
                                size_bytes: Some(blob.len() as u64),
                                note: None,
                            });
                        }
                        None => images.push(ImageInfo {
                            filename: None,
                            ext: None,
                            size_bytes: None,
                            note: Some(LINKED_NOTE.to_string()),
                        }),
                    }
                }
                "graphicFrame" => {
                    if let Some(table) = table_from_frame(*shape) {
                        tables.push(table);
                    }
                    if let Some(rid) = chart_rid(*shape) {
                        if let Some(rel) = rels.get(&rid) {
                            let cpart = resolve_part(part, &rel.target);
                            if let Some(bytes) = parts.get(&cpart) {
                                let xml = String::from_utf8_lossy(bytes).into_owned();
                                charts.push(parse_chart(&xml));
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let notes = rels
            .values()
            .find(|r| r.rel_type.ends_with("/notesSlide"))
            .map(|r| resolve_part(part, &r.target))
            .and_then(|p| parts.get(&p).cloned())
            .map(|bytes| {
                let xml = String::from_utf8_lossy(&bytes).into_owned();
                notes_text_from_xml(&xml)
            });
        slides.push(SlideRecord {
            index,
            layout,
            texts,
            tables,
            images,
            charts,
            notes,
        });
    }

    Ok(Outline {
        slide_size_inches: size,
        slide_count: pres.slide_rids.len().max(slides.len()),
        layouts_available,
        slides,
    })
}

/// Notes placeholder text of a `notesSlide` part (`""` when no text).
fn notes_text_from_xml(xml: &str) -> String {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return String::new();
    };
    let paras: Vec<String> = doc
        .descendants()
        .filter(|n| is_elem(*n, NS_A, "p"))
        .map(paragraph_text)
        .collect();
    let joined = paras.join("\n");
    joined.trim().to_string()
}

fn read_all_parts(path: &Path) -> Result<HashMap<String, Vec<u8>>, PptxError> {
    let file = std::fs::File::open(path).map_err(|e| PptxError::Io(e.to_string()))?;
    let mut zf = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| PptxError::Zip(format!("Not a valid pptx: {e}")))?;
    let mut parts = HashMap::new();
    let names: Vec<String> = zf.file_names().map(str::to_string).collect();
    for name in names {
        if name.ends_with('/') {
            continue;
        }
        let mut entry = zf
            .by_name(&name)
            .map_err(|e| PptxError::Zip(format!("Not a valid pptx: {e}")))?;
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|e| PptxError::Zip(format!("Not a valid pptx: {e}")))?;
        parts.insert(name, bytes);
    }
    Ok(parts)
}

/// Executor: `--outline` payload for a `.pptx` file.
pub fn read_outline(path: &Path) -> Result<Outline, PptxError> {
    let parts = read_all_parts(path)?;
    outline_from_parts(&parts)
}

/// Executor: `--notes` payload (one entry per slide, `None` without notes).
pub fn read_notes(path: &Path) -> Result<Vec<Option<String>>, PptxError> {
    Ok(read_outline(path)?
        .slides
        .into_iter()
        .map(|s| s.notes)
        .collect())
}

/// Executor: `--images DIR` export; skips linked/unreadable pictures.
/// Creates `out_dir`, writes `slide{i}_img{j}.{ext}`, returns path strings.
pub fn export_images_to_dir(path: &Path, out_dir: &Path) -> Result<Vec<String>, PptxError> {
    let parts = read_all_parts(path)?;
    let pres_bytes = parts
        .get("ppt/presentation.xml")
        .ok_or_else(|| PptxError::MissingPart("ppt/presentation.xml".to_string()))?;
    let pres = parse_presentation(&String::from_utf8_lossy(pres_bytes))?;
    let pres_rels = match parts.get("ppt/_rels/presentation.xml.rels") {
        Some(bytes) => parse_rels(&String::from_utf8_lossy(bytes))?,
        None => HashMap::new(),
    };
    let mut slide_parts: Vec<String> = pres
        .slide_rids
        .iter()
        .filter_map(|rid| pres_rels.get(rid))
        .map(|rel| resolve_part("ppt/presentation.xml", &rel.target))
        .filter(|p| parts.contains_key(p))
        .collect();
    if slide_parts.is_empty() {
        let mut names: Vec<String> = parts
            .keys()
            .filter(|k| {
                k.starts_with("ppt/slides/slide") && k.ends_with(".xml") && !k.contains("/_rels/")
            })
            .cloned()
            .collect();
        names.sort();
        slide_parts = names;
    }
    std::fs::create_dir_all(out_dir).map_err(|e| PptxError::Io(e.to_string()))?;
    let mut written = Vec::new();
    for (i, part) in slide_parts.iter().enumerate() {
        let xml = String::from_utf8_lossy(&parts[part]).into_owned();
        let rels_part = format!(
            "ppt/slides/_rels/{}.rels",
            part.rsplit('/').next().unwrap_or(part)
        );
        let rels = match parts.get(&rels_part) {
            Some(bytes) => parse_rels(&String::from_utf8_lossy(bytes))?,
            None => HashMap::new(),
        };
        let doc = roxmltree::Document::parse(&xml)
            .map_err(|e| PptxError::Xml(format!("{part}: {e}")))?;
        let sptree = doc
            .descendants()
            .find(|n| is_elem(*n, NS_P, "spTree"));
        let mut flat = Vec::new();
        if let Some(tree) = sptree {
            collect_flat_shapes(tree, &mut flat);
        }
        for (j, shape) in flat.iter().enumerate() {
            if shape.tag_name().name() != "pic" {
                continue;
            }
            let (embed, _) = pic_blip(*shape);
            let Some(id) = embed else { continue };
            let Some(rel) = rels.get(&id) else { continue };
            let cpart = resolve_part(part, &rel.target);
            let Some(blob) = parts.get(&cpart) else {
                continue;
            };
            let ext = image_extension(&cpart);
            let name = image_export_filename(i, j, &ext);
            let dest = out_dir.join(&name);
            std::fs::write(&dest, blob).map_err(|e| PptxError::Io(e.to_string()))?;
            written.push(dest.to_string_lossy().into_owned());
        }
    }
    Ok(written)
}

/// Outline record as upstream `--outline` JSON (`ok`, sizes, slides).
pub fn outline_to_json(outline: &Outline) -> Value {
    let slides: Vec<Value> = outline
        .slides
        .iter()
        .map(|s| {
            let images: Vec<Value> = s
                .images
                .iter()
                .map(|img| match &img.note {
                    Some(note) => json!({
                        "filename": img.filename,
                        "ext": img.ext,
                        "size_bytes": img.size_bytes,
                        "note": note,
                    }),
                    None => json!({
                        "filename": img.filename,
                        "ext": img.ext,
                        "size_bytes": img.size_bytes,
                    }),
                })
                .collect();
            let charts: Vec<Value> = s
                .charts
                .iter()
                .map(|c| {
                    json!({
                        "type": c.chart_type,
                        "categories": c.categories,
                        "series": c.series.iter().map(|ser| json!({
                            "name": ser.name,
                            "values": ser.values,
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            json!({
                "index": s.index,
                "layout": s.layout,
                "texts": s.texts,
                "tables": s.tables,
                "images": images,
                "charts": charts,
                "notes": s.notes,
            })
        })
        .collect();
    json!({
        "ok": true,
        "slide_size_inches": outline.slide_size_inches,
        "slide_count": outline.slide_count,
        "layouts_available": outline.layouts_available,
        "slides": slides,
    })
}

/// Notes list as upstream `--notes` JSON.
pub fn notes_to_json(notes: &[Option<String>]) -> Value {
    json!({ "ok": true, "notes": notes })
}

/// Export list as upstream `--images` JSON.
pub fn export_to_json(exported: &[String]) -> Value {
    json!({ "ok": true, "exported": exported })
}

/// Slide part names referenced by a presentation (pure; falls back to scan).
pub fn ordered_slide_parts(
    pres: &PresentationInfo,
    pres_rels: &HashMap<String, Rel>,
    available: &HashSet<String>,
) -> Vec<String> {
    let ordered: Vec<String> = pres
        .slide_rids
        .iter()
        .filter_map(|rid| pres_rels.get(rid))
        .map(|rel| resolve_part("ppt/presentation.xml", &rel.target))
        .filter(|p| available.contains(p))
        .collect();
    if !ordered.is_empty() {
        return ordered;
    }
    let mut names: Vec<String> = available
        .iter()
        .filter(|k| {
            k.starts_with("ppt/slides/slide") && k.ends_with(".xml") && !k.contains("/_rels/")
        })
        .cloned()
        .collect();
    names.sort();
    names
}
