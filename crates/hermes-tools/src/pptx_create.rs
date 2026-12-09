//! Create a `.pptx` presentation from a JSON deck spec.
//!
//! PARITY: skills/productivity/microsoft-office/scripts/pptx_create.py @ a6d60ed
//! (228 LOC, ported 1:1).
//!
//! Spec shape mirrors the upstream module docstring: all positions/sizes in
//! inches, colors as RRGGBB hex. `{"slide_size": "16:9"|"4:3", "slides": [...]}`.
//! Slide fields: `layout` (title, title_content, section, two_content,
//! title_only, blank), `title`, `subtitle`, `bullets` (strings or
//! `{text, level, bold, italic, size, color, font, link}`), `background`,
//! `footer`, `slide_number`, `notes`, `images` (`path, left, top, width,
//! height`), `tables` (`left, top, width, height, rows`), `shapes`
//! (`type, left, top, width, height, fill, text, text_color`), `charts`
//! (`type, left, top, width, height, title, categories, series`).
//! Chart types: bar, bar_h, line, pie. Shape types: rectangle,
//! rounded_rectangle, oval, diamond, right_arrow, chevron.
//!
//! PORT SEAMS (documented divergences):
//! - python-pptx starts from its bundled default template; this port emits
//!   the minimal OOXML package from scratch (`zip` with deflate, the only
//!   Office-capable dep already in the tree). Lengths use EMU
//!   (`Inches * 914400`); font sizes use 100ths of a point like DrawingML.
//! - Image bytes come from disk like upstream (`add_picture(path)`);
//!   native dimensions are sniffed from PNG IHDR / JPEG SOF headers with
//!   stdlib code (no Pillow here). `width`/`height` in inches scale the
//!   other axis by aspect; with neither, the native size lands at 96dpi
//!   (914400 EMU per inch / 9525 EMU per px, same as the docx_create port).
//! - `copy_layout_placeholder` (footer idx 11, slide-number idx 12) is
//!   emitted as real footer/slide-number shapes carrying those placeholder
//!   indices, so readers see the same texts; there is no template to copy.
//! - The CLI print (`{"ok", "output", "slides"}`) is a caller concern:
//!   [`create_pptx`] returns [`CreateSummary`] with the same values.

use std::io::Write;
use std::path::Path;

use serde_json::Value;

/// Raised when the spec or an asset cannot be turned into a deck.
#[derive(Debug)]
pub struct PptxCreateError(pub String);

impl std::fmt::Display for PptxCreateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for PptxCreateError {}

/// EMU per inch (Office Open XML unit).
pub const EMU_PER_INCH: f64 = 914_400.0;

/// Upstream `LAYOUTS` (names to python-pptx `slide_layouts` indices).
pub const LAYOUTS: &[(&str, usize)] = &[
    ("title", 0),
    ("title_content", 1),
    ("section", 2),
    ("two_content", 3),
    ("title_only", 5),
    ("blank", 6),
];

/// Layout display names by index (python-pptx default template names for the
/// indices upstream addresses; index 4 is the unused "Comparison" slot).
pub const LAYOUT_NAMES: &[&str] = &[
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Two Content",
    "Comparison",
    "Title Only",
    "Blank",
];

/// Upstream `CHART_TYPES` keys.
pub const CHART_TYPES: &[&str] = &["bar", "bar_h", "line", "pie"];

/// Upstream `SHAPE_TYPES` keys.
pub const SHAPE_TYPES: &[&str] = &[
    "rectangle",
    "rounded_rectangle",
    "oval",
    "diamond",
    "right_arrow",
    "chevron",
];

const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Inches to EMU, matching `pptx.util.Inches`.
pub fn inches_to_emu(inches: f64) -> i64 {
    (inches * EMU_PER_INCH).round() as i64
}

/// Points to DrawingML `sz` (100ths of a point).
pub fn pt_to_sz(pt: f64) -> i64 {
    (pt * 100.0).round() as i64
}

/// Upstream layout index (`LAYOUTS.get(..., 1)`); unknown names fall back to 1.
pub fn layout_index(name: &str) -> usize {
    LAYOUTS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, i)| *i)
        .unwrap_or(1)
}

/// Layout display name for an index (fallback `"Blank"`).
pub fn layout_name(idx: usize) -> &'static str {
    LAYOUT_NAMES.get(idx).copied().unwrap_or("Blank")
}

/// DrawingML preset geometry for an upstream shape type.
pub fn shape_prst(shape_type: &str) -> &'static str {
    match shape_type {
        "rounded_rectangle" => "roundRect",
        "oval" => "ellipse",
        "diamond" => "diamond",
        "right_arrow" => "rightArrow",
        "chevron" => "chevron",
        _ => "rect",
    }
}

/// Whether a shape type name is one upstream accepts.
pub fn is_shape_type(name: &str) -> bool {
    SHAPE_TYPES.contains(&name)
}

/// Whether a chart type name is one upstream accepts.
pub fn is_chart_type(name: &str) -> bool {
    CHART_TYPES.contains(&name)
}

/// Slide size in EMU (`16:9` default; anything else is `4:3`, like upstream).
pub fn slide_size_emu(slide_size: &str) -> (i64, i64) {
    if slide_size == "16:9" {
        (inches_to_emu(13.333), inches_to_emu(7.5))
    } else {
        (inches_to_emu(10.0), inches_to_emu(7.5))
    }
}

/// One bullet (`add_bullets` item: string or `{text, level, ...}`).
#[derive(Debug, Clone, Default)]
pub struct BulletSpec {
    pub text: String,
    pub level: u32,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub size: Option<f64>,
    pub color: Option<String>,
    pub font: Option<String>,
    pub link: Option<String>,
}

/// One image (`add_picture` row).
#[derive(Debug, Clone)]
pub struct ImageSpec {
    pub path: String,
    pub left: f64,
    pub top: f64,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

/// One table (`add_table` row).
#[derive(Debug, Clone)]
pub struct TableSpec {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub rows: Vec<Vec<String>>,
}

/// One autoshow shape (`add_shape` row).
#[derive(Debug, Clone)]
pub struct ShapeSpec {
    pub shape_type: String,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub fill: Option<String>,
    pub text: Option<String>,
    pub text_color: Option<String>,
}

/// One chart (`add_chart` row). Series keep spec order.
#[derive(Debug, Clone, Default)]
pub struct ChartSpec {
    pub chart_type: String,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub title: Option<String>,
    pub categories: Vec<String>,
    pub series: Vec<(String, Vec<f64>)>,
}

/// One slide (`build_slide` input).
#[derive(Debug, Clone, Default)]
pub struct SlideSpec {
    pub layout: String,
    pub layout_idx: usize,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub bullets: Vec<BulletSpec>,
    pub background: Option<String>,
    pub footer: Option<String>,
    pub slide_number: bool,
    pub notes: Option<String>,
    pub images: Vec<ImageSpec>,
    pub tables: Vec<TableSpec>,
    pub shapes: Vec<ShapeSpec>,
    pub charts: Vec<ChartSpec>,
}

/// Parsed deck (the JSON object `main` loads).
#[derive(Debug, Clone, Default)]
pub struct DeckSpec {
    pub slide_size: String,
    pub slides: Vec<SlideSpec>,
}

/// What `main` prints: success flag, output path, and slide count.
#[derive(Debug, Clone)]
pub struct CreateSummary {
    pub output: String,
    pub slides: usize,
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn opt_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn opt_f64(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

fn opt_bool(v: &Value, key: &str) -> Option<bool> {
    v.get(key).and_then(Value::as_bool)
}

fn cell_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        _ => v.to_string(),
    }
}

fn opt_text(v: &Value, key: &str) -> Option<String> {
    match v.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(other) => Some(cell_text(other)),
    }
}

fn check_hex(color: &str) -> Result<(), PptxCreateError> {
    let ok = color.len() == 6 && color.bytes().all(|b| b.is_ascii_hexdigit());
    if ok {
        Ok(())
    } else {
        Err(PptxCreateError(format!("invalid color: {color}")))
    }
}

fn parse_bullet(v: &Value) -> Result<BulletSpec, PptxCreateError> {
    if let Some(s) = v.as_str() {
        return Ok(BulletSpec {
            text: s.to_string(),
            ..Default::default()
        });
    }
    let Some(_) = v.as_object() else {
        return Err(PptxCreateError("bullet must be a string or object".to_string()));
    };
    let text = v
        .get("text")
        .map(cell_text)
        .unwrap_or_default();
    let level = v.get("level").and_then(Value::as_u64).unwrap_or(0) as u32;
    if let Some(color) = opt_str(v, "color") {
        check_hex(color)?;
    }
    Ok(BulletSpec {
        text,
        level,
        bold: opt_bool(v, "bold"),
        italic: opt_bool(v, "italic"),
        size: opt_f64(v, "size"),
        color: opt_str(v, "color").map(str::to_string),
        font: opt_str(v, "font").map(str::to_string),
        link: opt_str(v, "link").map(str::to_string),
    })
}

fn parse_image(v: &Value, i: usize) -> Result<ImageSpec, PptxCreateError> {
    let path = v.get("path").and_then(Value::as_str).ok_or_else(|| {
        PptxCreateError(format!("spec.slides images[{i}]: missing \"path\""))
    })?;
    Ok(ImageSpec {
        path: path.to_string(),
        left: opt_f64(v, "left").unwrap_or(1.0),
        top: opt_f64(v, "top").unwrap_or(1.0),
        width: opt_f64(v, "width"),
        height: opt_f64(v, "height"),
    })
}

fn parse_table(v: &Value, i: usize) -> Result<TableSpec, PptxCreateError> {
    let rows: Vec<Vec<String>> = v
        .get("rows")
        .and_then(Value::as_array)
        .map(|rs| {
            rs.iter()
                .map(|r| {
                    r.as_array()
                        .map(|cells| cells.iter().map(cell_text).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    if rows.is_empty() {
        return Err(PptxCreateError(format!(
            "spec.slides tables[{i}]: missing \"rows\""
        )));
    }
    Ok(TableSpec {
        left: opt_f64(v, "left").unwrap_or(1.0),
        top: opt_f64(v, "top").unwrap_or(2.0),
        width: opt_f64(v, "width").unwrap_or(6.0),
        height: opt_f64(v, "height").unwrap_or(2.0),
        rows,
    })
}

fn parse_shape(v: &Value) -> Result<ShapeSpec, PptxCreateError> {
    if let Some(fill) = opt_str(v, "fill") {
        check_hex(fill)?;
    }
    if let Some(color) = opt_str(v, "text_color") {
        check_hex(color)?;
    }
    Ok(ShapeSpec {
        shape_type: opt_str(v, "type").unwrap_or("rectangle").to_string(),
        left: opt_f64(v, "left").unwrap_or(1.0),
        top: opt_f64(v, "top").unwrap_or(1.0),
        width: opt_f64(v, "width").unwrap_or(2.0),
        height: opt_f64(v, "height").unwrap_or(1.0),
        fill: opt_str(v, "fill").map(str::to_string),
        text: opt_text(v, "text"),
        text_color: opt_str(v, "text_color").map(str::to_string),
    })
}

fn parse_chart(v: &Value, i: usize) -> Result<ChartSpec, PptxCreateError> {
    let categories: Vec<String> = v
        .get("categories")
        .and_then(Value::as_array)
        .map(|cs| cs.iter().map(cell_text).collect())
        .unwrap_or_default();
    if categories.is_empty() {
        return Err(PptxCreateError(format!(
            "spec.slides charts[{i}]: missing \"categories\""
        )));
    }
    let Some(map) = v.get("series").and_then(Value::as_object) else {
        return Err(PptxCreateError(format!(
            "spec.slides charts[{i}]: missing \"series\""
        )));
    };
    let mut series = Vec::with_capacity(map.len());
    for (name, vals) in map {
        let nums: Vec<f64> = vals
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        series.push((name.clone(), nums));
    }
    Ok(ChartSpec {
        chart_type: opt_str(v, "type").unwrap_or("bar").to_string(),
        left: opt_f64(v, "left").unwrap_or(1.0),
        top: opt_f64(v, "top").unwrap_or(2.0),
        width: opt_f64(v, "width").unwrap_or(6.0),
        height: opt_f64(v, "height").unwrap_or(4.0),
        title: opt_text(v, "title"),
        categories,
        series,
    })
}

fn parse_slide(v: &Value, _i: usize) -> Result<SlideSpec, PptxCreateError> {
    let layout = opt_str(v, "layout").unwrap_or("title_content").to_string();
    let layout_idx = layout_index(&layout);
    let mut bullets = Vec::new();
    if let Some(arr) = v.get("bullets").and_then(Value::as_array) {
        for b in arr {
            bullets.push(parse_bullet(b)?);
        }
    }
    if let Some(bg) = opt_str(v, "background") {
        check_hex(bg)?;
    }
    let mut images = Vec::new();
    if let Some(arr) = v.get("images").and_then(Value::as_array) {
        for (k, item) in arr.iter().enumerate() {
            images.push(parse_image(item, k)?);
        }
    }
    let mut tables = Vec::new();
    if let Some(arr) = v.get("tables").and_then(Value::as_array) {
        for (k, item) in arr.iter().enumerate() {
            tables.push(parse_table(item, k)?);
        }
    }
    let mut shapes = Vec::new();
    if let Some(arr) = v.get("shapes").and_then(Value::as_array) {
        for item in arr {
            shapes.push(parse_shape(item)?);
        }
    }
    let mut charts = Vec::new();
    if let Some(arr) = v.get("charts").and_then(Value::as_array) {
        for (k, item) in arr.iter().enumerate() {
            charts.push(parse_chart(item, k)?);
        }
    }
    Ok(SlideSpec {
        layout_idx,
        layout,
        title: opt_text(v, "title"),
        subtitle: opt_text(v, "subtitle"),
        bullets,
        background: opt_str(v, "background").map(str::to_string),
        footer: opt_text(v, "footer"),
        slide_number: v
            .get("slide_number")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        notes: opt_text(v, "notes"),
        images,
        tables,
        shapes,
        charts,
    })
}

/// Parse the JSON deck object `main` loads from the spec file.
pub fn parse_spec(spec: &Value) -> Result<DeckSpec, PptxCreateError> {
    let slide_size = opt_str(spec, "slide_size").unwrap_or("16:9").to_string();
    let mut slides = Vec::new();
    if let Some(arr) = spec.get("slides").and_then(Value::as_array) {
        for (i, s) in arr.iter().enumerate() {
            slides.push(parse_slide(s, i)?);
        }
    }
    Ok(DeckSpec { slide_size, slides })
}

fn png_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24
        && bytes[0..8] == *b"\x89PNG\r\n\x1a\n"
        && bytes[12..16] == *b"IHDR"
    {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    None
}

fn jpeg_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = bytes[i + 1];
        if m == 0xD8 || m == 0xD9 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            break;
        }
        if matches!(
            m,
            0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF
        ) && len >= 7
        {
            let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        i += 2 + len;
    }
    None
}

struct ImageAsset {
    part: String,
    bytes: Vec<u8>,
}

fn image_ext(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_else(|| "png".to_string())
}

fn image_extents(
    bytes: &[u8],
    width_in: Option<f64>,
    height_in: Option<f64>,
) -> (i64, i64) {
    let dims = png_dims(bytes).or_else(|| jpeg_dims(bytes));
    match (width_in, height_in, dims) {
        (Some(w), Some(h), _) => (inches_to_emu(w), inches_to_emu(h)),
        (Some(w), None, Some((pw, ph))) => {
            let cx = inches_to_emu(w);
            (cx, cx * ph as i64 / pw as i64)
        }
        (None, Some(h), Some((pw, ph))) => {
            let cy = inches_to_emu(h);
            (cy * pw as i64 / ph as i64, cy)
        }
        (Some(w), None, None) => {
            let cx = inches_to_emu(w);
            (cx, cx)
        }
        (None, Some(h), None) => {
            let cy = inches_to_emu(h);
            (cy, cy)
        }
        (None, None, Some((pw, ph))) => (pw as i64 * 9525, ph as i64 * 9525),
        (None, None, None) => (inches_to_emu(2.0), inches_to_emu(2.0)),
    }
}

fn run_xml(text: &str, bullet: &BulletSpec, hlink_rid: Option<&str>) -> String {
    let mut pr = String::from("<a:rPr");
    if let Some(size) = bullet.size {
        pr.push_str(&format!(" sz=\"{}\"", pt_to_sz(size)));
    }
    if bullet.bold == Some(true) {
        pr.push_str(" b=\"1\"");
    }
    if bullet.italic == Some(true) {
        pr.push_str(" i=\"1\"");
    }
    let mut inner = String::new();
    if let Some(font) = &bullet.font {
        inner.push_str(&format!(
            "<a:latin typeface=\"{}\"/>",
            xml_escape(font)
        ));
    }
    if let Some(color) = &bullet.color {
        inner.push_str(&format!(
            "<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>",
            xml_escape(color)
        ));
    }
    if let Some(rid) = hlink_rid {
        inner.push_str(&format!("<a:hlinkClick r:id=\"{rid}\"/>"));
    }
    let mut s = String::new();
    if inner.is_empty() && pr == "<a:rPr" {
        s.push_str("<a:r>");
    } else {
        pr.push('>');
        pr.push_str(&inner);
        pr.push_str("</a:rPr>");
        s.push_str(&format!("<a:r>{pr}"));
    }
    let preserve = if text.starts_with([' ', '\t']) || text.ends_with([' ', '\t']) {
        " xml:space=\"preserve\""
    } else {
        ""
    };
    s.push_str(&format!("<a:t{preserve}>{}</a:t></a:r>", xml_escape(text)));
    s
}

fn para_xml(texts: &[(String, BulletSpec, Option<String>)], level: u32) -> String {
    let mut s = format!("<a:p><a:pPr lvl=\"{level}\"/>");
    for (text, bullet, hlink) in texts {
        s.push_str(&run_xml(text, bullet, hlink.as_deref()));
    }
    s.push_str("</a:p>");
    s
}

fn txbody_xml(paras: &[String]) -> String {
    let mut s = String::from("<p:txBody><a:bodyPr/><a:lstStyle/>");
    for p in paras {
        s.push_str(p);
    }
    s.push_str("</p:txBody>");
    s
}

fn shape_id(next: &mut u32) -> u32 {
    let id = *next;
    *next += 1;
    id
}

struct SlideRels {
    entries: Vec<(String, String, String, bool)>,
    next: u32,
}

impl SlideRels {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            next: 2,
        }
    }

    fn add(&mut self, typ: &str, target: &str, external: bool) -> String {
        let rid = format!("rId{}", self.next);
        self.next += 1;
        self.entries.push((rid.clone(), typ.to_string(), target.to_string(), external));
        rid
    }
}

fn title_para(title: &str) -> String {
    format!(
        "<a:p><a:pPr algn=\"ctr\"/><a:r><a:rPr sz=\"2800\" b=\"1\"/>\
<a:t xml:space=\"preserve\">{}</a:t></a:r></a:p>",
        xml_escape(title)
    )
}

#[allow(clippy::too_many_arguments)]
fn textbox_shape(
    id: u32,
    left: i64,
    top: i64,
    cx: i64,
    cy: i64,
    paras: &[String],
    ph: Option<&str>,
) -> String {
    let nvpr = match ph {
        Some(ph) => format!("<p:nvPr>{ph}</p:nvPr>"),
        None => "<p:nvPr/>".to_string(),
    };
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"TextBox {id}\"/>\
<p:cNvSpPr txBox=\"1\"/>{nvpr}</p:nvSpPr>\
<p:spPr><a:xfrm><a:off x=\"{left}\" y=\"{top}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/>\
</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>{}</p:sp>",
        txbody_xml(paras)
    )
}

fn bullets_paras(bullets: &[BulletSpec], rels: &mut SlideRels) -> Vec<String> {
    let mut paras = Vec::with_capacity(bullets.len());
    for b in bullets {
        let hlink = b.link.as_ref().map(|url| {
            rels.add(
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink",
                url,
                true,
            )
        });
        paras.push(para_xml(
            &[(b.text.clone(), b.clone(), hlink)],
            b.level,
        ));
    }
    paras
}

fn table_cell_xml(text: &str) -> String {
    format!(
        "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>\
<a:p><a:r><a:t xml:space=\"preserve\">{}</a:t></a:r></a:p></a:txBody>\
<a:tcPr/></a:tc>",
        xml_escape(text)
    )
}

fn table_frame(id: u32, tbl: &TableSpec) -> String {
    let ncols = tbl.rows.first().map(Vec::len).unwrap_or(0).max(1);
    let left = inches_to_emu(tbl.left);
    let top = inches_to_emu(tbl.top);
    let cx = inches_to_emu(tbl.width);
    let cy = inches_to_emu(tbl.height);
    let mut grid = String::new();
    for _ in 0..ncols {
        grid.push_str("<a:gridCol w=\"100000\"/>");
    }
    let mut rows = String::new();
    for row in &tbl.rows {
        rows.push_str("<a:tr h=\"200000\">");
        for c in 0..ncols {
            let text = row.get(c).map(String::as_str).unwrap_or("");
            rows.push_str(&table_cell_xml(text));
        }
        rows.push_str("</a:tr>");
    }
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Table {id}\"/>\
<p:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></p:cNvGraphicFramePr>\
<p:nvPr/></p:nvGraphicFramePr>\
<p:xfrm><a:off x=\"{left}\" y=\"{top}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></p:xfrm>\
<a:graphic xmlns:a=\"{NS_A}\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\">\
<a:tbl><a:tblPr/><a:tblGrid>{grid}</a:tblGrid>{rows}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
    )
}

fn shape_frame(id: u32, shp: &ShapeSpec) -> String {
    let left = inches_to_emu(shp.left);
    let top = inches_to_emu(shp.top);
    let cx = inches_to_emu(shp.width);
    let cy = inches_to_emu(shp.height);
    let prst = shape_prst(&shp.shape_type);
    let fill = match &shp.fill {
        Some(color) => format!(
            "<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>",
            xml_escape(color)
        ),
        None => "<a:noFill/>".to_string(),
    };
    let txbody = match &shp.text {
        Some(text) => {
            let run = match &shp.text_color {
                Some(color) => format!(
                    "<a:r><a:rPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:rPr>\
<a:t xml:space=\"preserve\">{}</a:t></a:r>",
                    xml_escape(color),
                    xml_escape(text)
                ),
                None => format!(
                    "<a:r><a:t xml:space=\"preserve\">{}</a:t></a:r>",
                    xml_escape(text)
                ),
            };
            format!(
                "<p:txBody><a:bodyPr/><a:lstStyle/><a:p>{run}</a:p></p:txBody>"
            )
        }
        None => "<p:txBody><a:bodyPr/><a:lstStyle/></p:txBody>".to_string(),
    };
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Shape {id}\"/>\
<p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
<p:spPr><a:xfrm><a:off x=\"{left}\" y=\"{top}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/>\
</a:xfrm><a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>{fill}</p:spPr>{txbody}</p:sp>"
    )
}

fn chart_xml(cht: &ChartSpec) -> String {
    let cats: String = cht
        .categories
        .iter()
        .enumerate()
        .map(|(i, c)| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", xml_escape(c)))
        .collect();
    let cat_block = format!(
        "<c:cat><c:strLit><c:ptCount val=\"{}\"/>{cats}</c:strLit></c:cat>",
        cht.categories.len()
    );
    let mut sers = String::new();
    for (i, (name, values)) in cht.series.iter().enumerate() {
        let pts: String = values
            .iter()
            .enumerate()
            .map(|(k, v)| format!("<c:pt idx=\"{k}\"><c:v>{v}</c:v></c:pt>"))
            .collect();
        sers.push_str(&format!(
            "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>\
<c:tx><c:v>{}</c:v></c:tx>{cat_block}\
<c:val><c:numLit><c:formatCode>General</c:formatCode>\
<c:ptCount val=\"{}\"/>{pts}</c:numLit></c:val></c:ser>",
            xml_escape(name),
            values.len()
        ));
    }
    let plot = match cht.chart_type.as_str() {
        "bar_h" => format!(
            "<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/>{sers}</c:barChart>"
        ),
        "line" => format!(
            "<c:lineChart><c:grouping val=\"standard\"/>{sers}</c:lineChart>"
        ),
        "pie" => format!("<c:pieChart>{sers}</c:pieChart>"),
        _ => format!(
            "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{sers}</c:barChart>"
        ),
    };
    let title = match &cht.title {
        Some(t) => format!(
            "<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx>\
<c:layout/><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>",
            xml_escape(t)
        ),
        None => "<c:autoTitleDeleted val=\"1\"/>".to_string(),
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<c:chartSpace xmlns:c=\"{NS_C}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\">\
<c:chart><c:plotArea><c:layout/>{plot}</c:plotArea>{title}</c:chart></c:chartSpace>"
    )
}

fn chart_frame(id: u32, cht: &ChartSpec, rid: &str) -> String {
    let left = inches_to_emu(cht.left);
    let top = inches_to_emu(cht.top);
    let cx = inches_to_emu(cht.width);
    let cy = inches_to_emu(cht.height);
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Chart {id}\"/>\
<p:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></p:cNvGraphicFramePr>\
<p:nvPr/></p:nvGraphicFramePr>\
<p:xfrm><a:off x=\"{left}\" y=\"{top}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></p:xfrm>\
<a:graphic xmlns:a=\"{NS_A}\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\">\
<c:chart xmlns:c=\"{NS_C}\" xmlns:r=\"{NS_R}\" r:id=\"{rid}\"/></a:graphicData></a:graphic></p:graphicFrame>"
    )
}

fn notes_xml(notes: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<p:notes xmlns:p=\"{NS_P}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\">\
<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/>\
<p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>\
<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"body\" idx=\"2\"/></p:nvPr></p:nvSpPr>\
<p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>\
<a:p><a:r><a:t xml:space=\"preserve\">{}</a:t></a:r></a:p></p:txBody></p:sp>\
</p:spTree></p:cSld></p:notes>",
        xml_escape(notes)
    )
}

struct SlideBuild {
    xml: String,
    rels: String,
    images: Vec<ImageAsset>,
    charts: Vec<String>,
    notes: Option<String>,
}

fn build_slide_xml(
    spec: &SlideSpec,
    slide_no: usize,
    slide_width: i64,
    images_base: usize,
    charts_base: usize,
) -> Result<SlideBuild, PptxCreateError> {
    let mut rels = SlideRels::new();
    let layout_part = format!("../slideLayouts/slideLayout{}.xml", spec.layout_idx + 1);
    let _ = rels.add(
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout",
        &layout_part,
        false,
    );
    let mut next_shape: u32 = 2;
    let mut tree = String::new();

    if spec.slide_number {
        let id = shape_id(&mut next_shape);
        tree.push_str(&format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Slide Number\"/>\
<p:cNvSpPr/><p:nvPr><p:ph type=\"sldNum\" sz=\"quarter\" idx=\"12\"/></p:nvPr></p:nvSpPr>\
<p:spPr><a:xfrm><a:off x=\"8000000\" y=\"6400000\"/><a:ext cx=\"1500000\" cy=\"300000\"/>\
</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:fld type=\"slidenum\"/></a:p></p:txBody></p:sp>"
        ));
    }
    if let Some(footer) = &spec.footer {
        let id = shape_id(&mut next_shape);
        tree.push_str(&format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Footer\"/>\
<p:cNvSpPr/><p:nvPr><p:ph type=\"ftr\" sz=\"quarter\" idx=\"11\"/></p:nvPr></p:nvSpPr>\
<p:spPr><a:xfrm><a:off x=\"457200\" y=\"6400000\"/><a:ext cx=\"6000000\" cy=\"300000\"/>\
</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody><a:bodyPr/><a:lstStyle/>\
<a:p><a:r><a:t xml:space=\"preserve\">{}</a:t></a:r></a:p></p:txBody></p:sp>",
            xml_escape(footer)
        ));
    }

    if let Some(title) = &spec.title {
        let id = shape_id(&mut next_shape);
        let cx = slide_width - inches_to_emu(1.0);
        tree.push_str(&format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Title\"/>\
<p:cNvSpPr/><p:nvPr><p:ph type=\"title\"/></p:nvPr></p:nvSpPr>\
<p:spPr><a:xfrm><a:off x=\"457200\" y=\"274320\"/><a:ext cx=\"{cx}\" cy=\"731520\"/>\
</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody><a:bodyPr/><a:lstStyle/>{}</p:txBody></p:sp>",
            title_para(title)
        ));
    }
    if let Some(subtitle) = &spec.subtitle {
        let id = shape_id(&mut next_shape);
        tree.push_str(&format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Subtitle\"/>\
<p:cNvSpPr/><p:nvPr><p:ph type=\"body\" sz=\"quarter\" idx=\"1\"/></p:nvPr></p:nvSpPr>\
<p:spPr><a:xfrm><a:off x=\"457200\" y=\"1200000\"/><a:ext cx=\"8000000\" cy=\"1000000\"/>\
</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody><a:bodyPr/><a:lstStyle/>\
<a:p><a:r><a:t xml:space=\"preserve\">{}</a:t></a:r></a:p></p:txBody></p:sp>",
            xml_escape(subtitle)
        ));
    }
    if !spec.bullets.is_empty() {
        let paras = bullets_paras(&spec.bullets, &mut rels);
        let id = shape_id(&mut next_shape);
        let ph = "<p:ph type=\"body\"/>";
        tree.push_str(&textbox_shape(
            id,
            inches_to_emu(0.5),
            inches_to_emu(1.5),
            inches_to_emu(9.0),
            inches_to_emu(5.0),
            &paras,
            Some(ph),
        ));
    }

    let mut images: Vec<ImageAsset> = Vec::new();
    for img in &spec.images {
        let bytes = std::fs::read(&img.path).map_err(|e| {
            PptxCreateError(format!("cannot read image {}: {e}", img.path))
        })?;
        let ext = image_ext(&img.path);
        let (cx, cy) = image_extents(&bytes, img.width, img.height);
        let n = images_base + images.len() + 1;
        let part = format!("../media/image{n}.{ext}");
        let rid = rels.add(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            &part,
            false,
        );
        let id = shape_id(&mut next_shape);
        let left = inches_to_emu(img.left);
        let top = inches_to_emu(img.top);
        tree.push_str(&format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\"/>\
<p:cNvPicPr/><p:nvPr/></p:nvPicPr>\
<p:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
<p:spPr><a:xfrm><a:off x=\"{left}\" y=\"{top}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/>\
</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"
        ));
        images.push(ImageAsset {
            part: part.trim_start_matches("../").to_string(),
            bytes,
        });
    }

    for tbl in &spec.tables {
        let id = shape_id(&mut next_shape);
        tree.push_str(&table_frame(id, tbl));
    }

    for shp in &spec.shapes {
        let id = shape_id(&mut next_shape);
        tree.push_str(&shape_frame(id, shp));
    }

    let mut charts: Vec<String> = Vec::new();
    for cht in &spec.charts {
        let n = charts_base + charts.len() + 1;
        let part = format!("../charts/chart{n}.xml");
        let rid = rels.add(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart",
            &part,
            false,
        );
        let id = shape_id(&mut next_shape);
        tree.push_str(&chart_frame(id, cht, &rid));
        charts.push(chart_xml(cht));
    }

    let bg = match &spec.background {
        Some(color) => format!(
            "<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></p:bgPr></p:bg>",
            xml_escape(color)
        ),
        None => String::new(),
    };
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<p:sld xmlns:p=\"{NS_P}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\">\
<p:cSld>{bg}<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/>\
<p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{tree}</p:spTree></p:cSld></p:sld>"
    );

    let mut rels_xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    rels_xml.push_str(&format!(
        "<Relationship Id=\"rId1\" Type=\"{NS_R}/slideLayout\" Target=\"{layout_part}\"/>"
    ));
    for (rid, typ, target, external) in rels.entries.iter().skip(1) {
        if *external {
            rels_xml.push_str(&format!(
                "<Relationship Id=\"{rid}\" Type=\"{typ}\" Target=\"{}\" TargetMode=\"External\"/>",
                xml_escape(target)
            ));
        } else {
            rels_xml.push_str(&format!(
                "<Relationship Id=\"{rid}\" Type=\"{typ}\" Target=\"{target}\"/>"
            ));
        }
    }
    let notes = spec.notes.clone();
    if notes.is_some() {
        let n = slide_no;
        rels_xml.push_str(&format!(
            "<Relationship Id=\"rIdNotes\" Type=\"{NS_R}/notesSlide\" Target=\"../notesSlides/notesSlide{n}.xml\"/>"
        ));
    }
    rels_xml.push_str("</Relationships>");

    Ok(SlideBuild {
        xml,
        rels: rels_xml,
        images,
        charts,
        notes,
    })
}

/// Build the `.pptx` bytes for a parsed deck (the `prs.save` step).
pub fn build_pptx(spec: &DeckSpec) -> Result<Vec<u8>, PptxCreateError> {
    let (sw, sh) = slide_size_emu(&spec.slide_size);
    let n = spec.slides.len();
    let mut slide_parts: Vec<SlideBuild> = Vec::with_capacity(n);
    let mut img_count = 0usize;
    let mut chart_count = 0usize;
    for (i, slide) in spec.slides.iter().enumerate() {
        let built = build_slide_xml(slide, i + 1, sw, img_count, chart_count)?;
        img_count += built.images.len();
        chart_count += built.charts.len();
        slide_parts.push(built);
    }

    let sld_ids: String = (0..n)
        .map(|i| {
            format!(
                "<p:sldId id=\"{}\" r:id=\"rId{}\"/>",
                256 + i,
                i + 2
            )
        })
        .collect();
    let presentation = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<p:presentation xmlns:p=\"{NS_P}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\">\
<p:sldMasterIdLst><p:sldMasterId r:id=\"rId1\"/></p:sldMasterIdLst>\
<p:sldIdLst>{sld_ids}</p:sldIdLst>\
<p:sldSz cx=\"{sw}\" cy=\"{sh}\"/></p:presentation>"
    );

    let mut pres_rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>\
<Relationship Id=\"rIdTheme\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"theme/theme1.xml\"/>",
    );
    for i in 0..n {
        pres_rels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{}.xml\"/>",
            i + 2,
            i + 1
        ));
    }
    pres_rels.push_str("</Relationships>");

    let mut layout_ids = String::new();
    for i in 0..7 {
        layout_ids.push_str(&format!(
            "<p:sldLayoutId id=\"{}\" r:id=\"rId{}\"/>",
            2147483649u64 + i as u64,
            i + 2
        ));
    }
    let master = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<p:sldMaster xmlns:p=\"{NS_P}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\">\
<p:cSld><p:bg><p:bgPr/></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/>\
<p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>\
<p:sldLayoutIdLst>{layout_ids}</p:sldLayoutIdLst>\
<p:txStyles><p:titleStyle><a:lvl1pPr/></p:titleStyle>\
<p:bodyStyle><a:lvl1pPr/></p:bodyStyle><p:otherStyle><a:lvl1pPr/></p:otherStyle></p:txStyles></p:sldMaster>"
    );
    let mut master_rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for i in 0..7 {
        master_rels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout{}.xml\"/>",
            i + 2,
            i + 1
        ));
    }
    master_rels.push_str(
        "<Relationship Id=\"rIdTheme\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/>",
    );
    master_rels.push_str("</Relationships>");

    let theme = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Hermes\">\
<a:themeElements><a:clrScheme name=\"Hermes\">\
<a:dk1><a:srgbClr val=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1>\
<a:dk2><a:srgbClr val=\"1F2937\"/></a:dk2><a:lt2><a:srgbClr val=\"EEEEEE\"/></a:lt2>\
</a:clrScheme><a:fmtScheme name=\"Hermes\"/></a:themeElements></a:theme>"
        .to_string();

    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/>\
<Default Extension=\"jpg\" ContentType=\"image/jpeg\"/>\
<Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
<Default Extension=\"gif\" ContentType=\"image/gif\"/>\
<Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>\
<Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/>\
<Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>",
    );
    for i in 0..7 {
        content_types.push_str(&format!(
            "<Override PartName=\"/ppt/slideLayouts/slideLayout{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>",
            i + 1
        ));
    }
    for i in 0..n {
        content_types.push_str(&format!(
            "<Override PartName=\"/ppt/slides/slide{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>",
            i + 1
        ));
    }
    let mut chart_idx = 0usize;
    for build in &slide_parts {
        for _ in &build.charts {
            chart_idx += 1;
            content_types.push_str(&format!(
                "<Override PartName=\"/ppt/charts/chart{chart_idx}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>"
            ));
        }
    }
    for (i, build) in slide_parts.iter().enumerate() {
        if build.notes.is_some() {
            content_types.push_str(&format!(
                "<Override PartName=\"/ppt/notesSlides/notesSlide{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>",
                i + 1
            ));
        }
    }
    content_types.push_str("</Types>");

    let package_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/>\
</Relationships>"
        .to_string();

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut part = |name: &str, data: &[u8]| -> Result<(), PptxCreateError> {
            zip.start_file(name, opts)
                .map_err(|e| PptxCreateError(format!("cannot write {name}: {e}")))?;
            zip.write_all(data)
                .map_err(|e| PptxCreateError(format!("cannot write {name}: {e}")))?;
            Ok(())
        };
        part("[Content_Types].xml", content_types.as_bytes())?;
        part("_rels/.rels", package_rels.as_bytes())?;
        part("ppt/presentation.xml", presentation.as_bytes())?;
        part("ppt/_rels/presentation.xml.rels", pres_rels.as_bytes())?;
        part("ppt/slideMasters/slideMaster1.xml", master.as_bytes())?;
        part(
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            master_rels.as_bytes(),
        )?;
        part("ppt/theme/theme1.xml", theme.as_bytes())?;
        for i in 0..7 {
            let name = layout_name(i);
            let layout = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<p:sldLayout xmlns:p=\"{NS_P}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" showMasterSp=\"1\">\
<p:cSld name=\"{name}\"><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/>\
<p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld></p:sldLayout>"
            );
            part(
                &format!("ppt/slideLayouts/slideLayout{}.xml", i + 1),
                layout.as_bytes(),
            )?;
            let layout_rels = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"{NS_R}/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>"
            );
            part(
                &format!("ppt/slideLayouts/_rels/slideLayout{}.xml.rels", i + 1),
                layout_rels.as_bytes(),
            )?;
        }
        let mut chart_seq = 0usize;
        for (i, build) in slide_parts.iter().enumerate() {
            part(
                &format!("ppt/slides/slide{}.xml", i + 1),
                build.xml.as_bytes(),
            )?;
            part(
                &format!("ppt/slides/_rels/slide{}.xml.rels", i + 1),
                build.rels.as_bytes(),
            )?;
            for asset in &build.images {
                part(&format!("ppt/media/{}", asset.part), &asset.bytes)?;
            }
            for chart in &build.charts {
                chart_seq += 1;
                part(
                    &format!("ppt/charts/chart{chart_seq}.xml"),
                    chart.as_bytes(),
                )?;
            }
            if let Some(notes) = &build.notes {
                part(
                    &format!("ppt/notesSlides/notesSlide{}.xml", i + 1),
                    notes_xml(notes).as_bytes(),
                )?;
                let notes_rels = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"{NS_R}/slide\" Target=\"../slides/slide{}.xml\"/></Relationships>",
                    i + 1
                );
                part(
                    &format!("ppt/notesSlides/_rels/notesSlide{}.xml.rels", i + 1),
                    notes_rels.as_bytes(),
                )?;
            }
        }
        zip.finish()
            .map_err(|e| PptxCreateError(format!("cannot finish .pptx: {e}")))?;
    }
    Ok(buf.into_inner())
}

/// Read a JSON spec file, build the deck, and write it to `output`.
///
/// Mirrors `main`: UTF-8 spec read, slide-size default, per-slide build,
/// then save. Returns the values `main` prints.
pub fn create_pptx(spec_path: &Path, output: &Path) -> Result<CreateSummary, PptxCreateError> {
    let raw = std::fs::read_to_string(spec_path).map_err(|e| {
        PptxCreateError(format!("cannot read spec {}: {e}", spec_path.display()))
    })?;
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| PptxCreateError(format!("invalid spec JSON: {e}")))?;
    let spec = parse_spec(&value)?;
    let bytes = build_pptx(&spec)?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                PptxCreateError(format!("cannot create {}: {e}", parent.display()))
            })?;
        }
    }
    std::fs::write(output, &bytes)
        .map_err(|e| PptxCreateError(format!("cannot write {}: {e}", output.display())))?;
    Ok(CreateSummary {
        output: output.to_string_lossy().into_owned(),
        slides: spec.slides.len(),
    })
}
